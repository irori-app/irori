use super::*;

#[test]
fn factors_outside_the_range_mean_none() {
    assert_eq!(factor(Some(1.25)), 1.25);
    assert_eq!(factor(Some(0.5)), 0.5);
    assert_eq!(factor(Some(3.0)), 3.0);
    assert_eq!(factor(None), 1.0);
    assert_eq!(factor(Some(0.0)), 1.0);
    assert_eq!(factor(Some(12.0)), 1.0);
    assert_eq!(factor(Some(f64::NAN)), 1.0);
}

#[test]
fn reads_gtks_variable() {
    assert_eq!(from_env(Some("1.5")), Some(1.5));
    assert_eq!(from_env(Some(" 0.8 ")), Some(0.8));
    assert_eq!(from_env(Some("big")), None);
    assert_eq!(from_env(None), None);
}
