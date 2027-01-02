use super::*;

#[test]
fn cube_shortcuts() {
    assert_eq!(binding("Delete"), Some((0u16.into(), 0xffff)));
    assert_eq!(binding("Shift_R+F12"), Some((ModMask::SHIFT, 0xffc9)));
    assert_eq!(
        binding("Alt_L+Control_L+k"),
        Some((ModMask::M1 | ModMask::CONTROL, 107))
    );
    assert!(binding("F77").is_none());
}
