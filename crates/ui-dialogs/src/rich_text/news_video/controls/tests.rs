use super::*;
#[test]
fn formats_long_and_short_videos() {
    assert_eq!(clock(Duration::from_secs(3632)), "1:00:32");
    assert_eq!(clock(Duration::from_secs(89)), "1:29");
}
