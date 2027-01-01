use super::*;

#[test]
fn brand_zstd_bundle_unpacks_all_svg_assets() {
    for (name, bytes) in [
        ("mark", mark_svg()),
        ("wordmark", wordmark_svg()),
        ("settings-sunset", settings_sunset_svg()),
        ("symbolic", symbolic_icon_svg()),
        ("wine-layers", wine_layers_svg()),
    ] {
        let text = std::str::from_utf8(&bytes)
            .unwrap_or_else(|e| panic!("{name} SVG is not valid UTF-8: {e}"));
        assert!(
            text.contains("<svg"),
            "{name} SVG missing <svg root element (len={})",
            bytes.len()
        );
    }
}
