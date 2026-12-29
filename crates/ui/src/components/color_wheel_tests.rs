use super::*;

#[test]
fn wheel_image_has_expected_dimensions() {
    let img = build_wheel_image();
    assert_eq!(img.frame_count(), 1);
    let size = img.size(0);
    assert_eq!(size.width.0, WHEEL_TEX_SIZE as i32);
    assert_eq!(size.height.0, WHEEL_TEX_SIZE as i32);
}
