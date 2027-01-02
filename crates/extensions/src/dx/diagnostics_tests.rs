#[test]
fn reports_only_anonymous_installation_state() {
    let report = super::run(&["--json".into()], false).unwrap();
    let fields: serde_json::Value = serde_json::from_str(&report.stdout).unwrap();
    assert_eq!(fields["probe"], false);
    assert_eq!(fields.as_object().unwrap().len(), 6);
    assert!(super::run(&["--probe".into()], true).is_err());
    let caps = super::run(&[], true).unwrap();
    let data: serde_json::Value = serde_json::from_str(&caps.stdout).unwrap();
    for name in data["templates"].as_array().unwrap() {
        assert!(
            name.as_str()
                .unwrap()
                .parse::<crate::ExtensionKind>()
                .is_ok()
        );
    }
}
