use super::*;
#[test]
#[ignore = "run alongside the packaged irori-ext-host helper"]
fn studio_runs_unsigned_drafts_with_custom_json() {
    let mut recipe = Recipe::studio();
    recipe.title = "Demo".into();
    for layout in [
        Layout::Panel,
        Layout::Collection,
        Layout::Badge,
        Layout::Request,
        Layout::Import,
    ] {
        recipe.select(layout);
        let sample = r#"{"data":{"score":78,"title":"Cloud city"}}"#;
        let report = draft_report(&recipe, sample).unwrap();
        assert!(report.archive.is_none());
        if layout == Layout::Request {
            assert!(report.display.contains("78"));
        }
        if layout == Layout::Import {
            assert!(report.display.contains("Cloud city"));
        }
        assert!(!report.safe.contains("Cloud city"));
    }
}
