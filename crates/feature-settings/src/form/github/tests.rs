use super::format_with_commas;

#[test]
fn formats_rate_limit_counts_with_commas() {
    assert_eq!(format_with_commas(0), "0");
    assert_eq!(format_with_commas(60), "60");
    assert_eq!(format_with_commas(999), "999");
    assert_eq!(format_with_commas(1000), "1,000");
    assert_eq!(format_with_commas(4998), "4,998");
    assert_eq!(format_with_commas(5000), "5,000");
    assert_eq!(format_with_commas(15_000), "15,000");
}
