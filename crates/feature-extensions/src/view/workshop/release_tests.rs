use super::*;
use serde_json::json;
#[test]
fn receipt_matches_exact_packet_and_is_plain_text() {
    let review = json!({"id":"demo","version":"1.0.0","author":"D","sha256":"zip"});
    let reply = json!({"schema":1,"id":"demo","version":"1.0.0","owner":"D","sha256":"zip","packet_sha256":"packet",
        "reviewer":"R","decision":"changes-requested","reason":"Revise credits"});
    let parse = |v: &serde_json::Value, d: &str| receipt(v.to_string().as_bytes(), d, &review);
    assert!(parse(&reply, "packet").is_ok());
    assert!(parse(&reply, "other").is_err());
    for (field, value) in [
        ("version", "1.1.0"),
        ("sha256", "bad"),
        ("reviewer", "d"),
        ("reason", "\u{202e}"),
        ("decision", "install"),
    ] {
        let mut v = reply.clone();
        v[field] = json!(value);
        assert!(parse(&v, "packet").is_err());
    }
}
#[test]
fn dependency_ranges_and_required_release_fields() {
    let mut values = ["D", "MIT", ">=1", "Changes", "Access", "a@>=1, <2; b@^3"].map(String::from);
    assert_eq!(
        metadata(&values).unwrap()["dependencies"],
        json!(["a@>=1, <2", "b@^3"])
    );
    values[2] = " ".into();
    assert!(metadata(&values).is_err());
}
