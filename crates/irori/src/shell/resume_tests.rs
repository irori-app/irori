use super::*;

#[test]
fn only_a_real_desktop_return_waits_for_input() {
    let mut f = Frames::default();
    assert!(!f.should_coalesce(false, true));
    assert!(!f.should_coalesce(true, true));
    assert!(f.should_coalesce(false, true));
    assert!(!f.should_coalesce(false, true));
    assert!(!f.should_coalesce(true, false));
    assert!(!f.should_coalesce(false, false));
}
