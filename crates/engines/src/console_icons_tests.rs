use super::{all_ids, id, svg};

#[test]
fn every_system_in_catalog_has_a_valid_monochrome_console_icon() {
    assert_eq!(all_ids().len(), crate::systems::all().len());
    assert!(id("unknown-console").is_none());
    assert!(svg("unknown-console").is_none());

    for sys in crate::systems::all() {
        assert_eq!(
            id(&sys.id),
            Some(sys.id.as_str()),
            "missing console icon id for {}",
            sys.id
        );
        let raw =
            svg(&sys.id).unwrap_or_else(|| panic!("missing embedded console SVG for {}", sys.id));
        let text = std::str::from_utf8(raw)
            .unwrap_or_else(|e| panic!("non-UTF-8 SVG for {}: {e}", sys.id));
        assert!(
            text.contains("viewBox=\"0 0 24 24\""),
            "console icon {} must use 24x24 viewBox",
            sys.id
        );
        assert!(
            !text.contains("<text"),
            "console icon {} must not rely on <text> elements",
            sys.id
        );
        assert!(
            !text.contains('#') && !text.contains("rgb("),
            "console icon {} must use monochrome currentColor, not hardcoded colours",
            sys.id
        );
        assert!(
            text.contains("<path")
                || text.contains("<rect")
                || text.contains("<circle")
                || text.contains("<line")
                || text.contains("<polygon")
                || text.contains("<polyline"),
            "console icon {} has no vector primitives",
            sys.id
        );
    }
}
