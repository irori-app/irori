use super::*;

#[test]
fn saving_changes_only_what_differs() {
    assert_eq!(change(Some("-novid"), " -novid "), None);
    assert_eq!(change(None, "   "), None);
    assert_eq!(change(Some("-novid"), ""), Some(None));
    assert_eq!(
        change(None, "%command% -x"),
        Some(Some("%command% -x".to_string()))
    );
}
