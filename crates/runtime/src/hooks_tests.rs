use super::*;

#[test]
fn url_encoding() {
    assert_eq!(encode("a b&c"), "a%20b%26c");
    assert_eq!(encode("fortnite"), "fortnite");
}
