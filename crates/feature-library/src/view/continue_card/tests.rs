use super::*;

#[test]
fn narrow_card_logo_decode_width_supersamples_without_exceeding_max() {
    // Default 1440px window secondary card (~13.11 rem): layout max is 7.21 rem
    // (~130 px), decode target lifts to 10.8 rem (~195 px -> 240 bucket).
    let narrow_max = (13.11_f32 * 0.55).min(CARD_LOGO_MAX_REM);
    let narrow_decode = logo_decode_width_rem(narrow_max);
    assert!(narrow_decode > 10.5 && narrow_decode < 11.0);
    assert!(narrow_decode / narrow_max <= 1.5 + f32::EPSILON);

    // Wide cards cap cleanly at CARD_LOGO_MAX_REM (16.0 rem).
    assert_eq!(logo_decode_width_rem(14.0), CARD_LOGO_MAX_REM);
    assert_eq!(logo_decode_width_rem(CARD_LOGO_MAX_REM), CARD_LOGO_MAX_REM);
}
