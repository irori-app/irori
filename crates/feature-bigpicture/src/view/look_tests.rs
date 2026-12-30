use super::*;

#[test]
fn logo_box_size_balances_compact_medium_and_wide_logos() {
    let base_h = 5.2;
    let (compact_h, compact_w) = logo_box_size(base_h, 40.0, Some(1.0 / 1.45));
    let (medium_h, _) = logo_box_size(base_h, 40.0, Some(1.0 / 2.8));
    let (wide_h, wide_w) = logo_box_size(base_h, 40.0, Some(1.0 / 5.0));
    assert!(compact_h > medium_h && medium_h > wide_h);
    assert!(compact_h > 6.5 && compact_h <= base_h * 1.38 + 1e-4);
    assert!(wide_h >= base_h * 0.72 - 1e-4 && wide_h < 4.0);
    assert!(wide_w <= base_h * 3.8 + 1e-4 && compact_w <= base_h * 3.8 + 1e-4);
    let (_, narrow_cap) = logo_box_size(base_h, 14.0, Some(1.0 / 5.0));
    assert_eq!(narrow_cap, 14.0);
}

#[test]
fn pack_overrides_forward_backdrop_blur_and_opacity() {
    let mut app = irori_settings_schema::AppSettings::default();
    app.big_picture.backdrop_blur = Some("soft".into());
    app.big_picture.backdrop_opacity = Some(60);
    let look = Look::from_app(&app);
    let ov = look.pack_overrides();
    assert_eq!(ov.backdrop_blur, Some(BackdropBlur::Soft));
    assert_eq!(ov.backdrop_opacity, Some(60));
    assert_eq!(look.backdrop_blur(), BackdropBlur::Soft);
    assert_eq!(look.backdrop_opacity(), Some(60));

    let auto_look = Look::from_app(&irori_settings_schema::AppSettings::default());
    let auto_ov = auto_look.pack_overrides();
    assert_eq!(auto_ov.backdrop_blur, None);
    assert_eq!(auto_ov.backdrop_opacity, None);
}
