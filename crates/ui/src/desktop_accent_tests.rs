use super::*;

#[test]
fn the_portals_accent_is_the_same_in_both_modes() {
    let blue = from_rgb8(0x35, 0x84, 0xe4);
    let colors = SystemColors::accent(Some(blue));
    assert_eq!(colors.light, colors.dark);
    let accent = colors.light.unwrap();
    assert_eq!(accent.shades, vec![blue]);
    assert_eq!(accent.selection, None);
    assert!(!colors.more_contrast);
    assert_eq!(colors.transparency, None);
    assert_eq!(colors.high_contrast, None);
}

#[test]
fn no_accent_is_no_accent_in_either_mode() {
    assert_eq!(SystemColors::accent(None), SystemColors::default());
}

#[test]
fn eight_bit_channels_cover_the_range() {
    assert_eq!(
        from_rgb8(0, 0x80, 0xff),
        Rgba {
            r: 0.0,
            g: 128.0 / 255.0,
            b: 1.0,
            a: 1.0
        }
    );
}

#[test]
fn extended_range_components_are_held_in_range() {
    let wide = from_unit(-0.1, 0.5, 1.2).unwrap();
    assert_eq!((wide.r, wide.g, wide.b, wide.a), (0.0, 0.5, 1.0, 1.0));
    assert_eq!(from_unit(0.2, f64::NAN, 0.2), None);
}

#[cfg(target_os = "linux")]
mod portal {
    use ashpd::desktop::Color;

    use super::super::*;

    #[test]
    fn a_colour_in_range_is_the_accent() {
        let accent = from_portal(Color::new(1.0, 0.5, 0.0)).unwrap();
        assert_eq!(
            (accent.r, accent.g, accent.b, accent.a),
            (1.0, 0.5, 0.0, 1.0)
        );
    }

    #[test]
    fn the_ends_of_the_range_count() {
        assert!(from_portal(Color::new(0.0, 0.0, 0.0)).is_some());
        assert!(from_portal(Color::new(1.0, 1.0, 1.0)).is_some());
    }

    #[test]
    fn any_channel_out_of_range_means_unset() {
        assert_eq!(from_portal(Color::new(-1.0, -1.0, -1.0)), None);
        assert_eq!(from_portal(Color::new(0.2, 1.5, 0.2)), None);
        assert_eq!(from_portal(Color::new(0.2, 0.2, f64::NAN)), None);
    }
}
