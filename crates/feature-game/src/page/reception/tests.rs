use super::*;

#[test]
fn languages_name_their_separator_by_a_thousand() {
    assert_eq!(separator("1,000"), ",");
    assert_eq!(separator("1.000"), ".");
    assert_eq!(separator("1\u{a0}000"), "\u{a0}");
    assert_eq!(separator("1000"), "");
    assert_eq!(separator("one thousand"), ",");
}

#[test]
fn digits_group_in_threes() {
    assert_eq!(group_digits(0, ","), "0");
    assert_eq!(group_digits(999, ","), "999");
    assert_eq!(group_digits(1000, ","), "1,000");
    assert_eq!(group_digits(1_234_567, "."), "1.234.567");
    assert_eq!(group_digits(12_345, "\u{202f}"), "12\u{202f}345");
}
