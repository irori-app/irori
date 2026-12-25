use super::*;

#[test]
fn markets_are_countries_not_languages() {
    assert_eq!(region_of("pt_BR").as_deref(), Some("BR"));
    assert_eq!(region_of("en_US.UTF-8").as_deref(), Some("US"));
    assert_eq!(region_of("sr_RS.UTF-8@latin").as_deref(), Some("RS"));
    assert_eq!(region_of("zh-Hant-TW").as_deref(), Some("TW"));
    assert_eq!(region_of("en"), None);
    assert_eq!(region_of("zh_Hans"), None);
    assert_eq!(region_of("C.UTF-8"), None);
}

#[test]
fn versions_compare_numerically() {
    assert!(newer("1.2.10.0", "1.2.9.0"));
    assert!(!newer("1.2.9.0", "1.2.10.0"));
    assert!(!newer("1.0.0.0", "1.0.0.0"));
    assert!(!newer("garbage", "1.0.0.0"));
    assert!(newer("1.0.0.1", "old"));
    assert!(!newer("1.0.0.1", ""));
}

#[test]
fn da_property_from_the_window_or_bare() {
    let prop = r#"{"sDAToken":"t","sDASessionKey":"k","sDAStartTime":"s","sDAExpires":"e","sSTSInlineFlowToken":"f","sSigninName":"a@b.c","K":"0123"}"#;
    let wrapped = serde_json::json!({ "text": prop }).to_string();
    assert_eq!(parse_da_property(&wrapped).unwrap().username, "a@b.c");
    assert_eq!(parse_da_property(prop).unwrap().puid, "0123");
    assert!(parse_da_property("{}").is_err());
    assert!(parse_da_property("not json").is_err());
}

#[test]
fn licence_failures_get_their_types() {
    let limit = license_error("Licensing failed (code 501)".into());
    assert_eq!(
        XboxUnavailable::of(&limit).map(|e| e.problem),
        Some(XboxProblem::DeviceLimit)
    );
    assert!(NotEntitled::of(&license_error("Microsoft refused the licence".into())).is_some());
    assert!(XboxUnavailable::of(&license_error("timeout".into())).is_none());
}

#[test]
fn account_hash_is_stable_and_hides_the_account() {
    assert_eq!(account_hash("abc"), account_hash("abc"));
    assert_ne!(account_hash("abc"), account_hash("abd"));
    assert!(!account_hash("abc").contains("abc"));
}

#[test]
fn login_url_localizes_market_safely() {
    assert!(login_url().contains("mkt=en-US"));
    assert!(login_url_for_locale("pt_BR").contains("mkt=pt-BR"));
    assert!(login_url_for_locale("bad\r\nvalue").contains("mkt=en-US"));
}
