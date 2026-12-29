use super::ActiveBackdrop;

#[test]
fn active_backdrop_defaults_empty() {
    assert!(ActiveBackdrop::default().0.is_none());
}
