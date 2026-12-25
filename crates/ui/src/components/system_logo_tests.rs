use super::*;

#[test]
fn every_system_logo_is_a_pure_vector_svg_with_viewbox_and_dimensions() {
    let svgs = crate::theme::unpack_zstd_bundle(SYSTEM_LOGOS_ZST)
        .expect("system logos bundle decompresses");
    assert_eq!(svgs.len(), LOGO_IDS.len());
    for (&id, raw) in LOGO_IDS.iter().zip(svgs.iter()) {
        let svg = std::str::from_utf8(raw).expect("UTF-8 SVG");
        assert!(svg.contains("<svg "), "{id}");
        assert!(svg.contains("viewBox="), "{id} missing viewBox");
        assert!(svg.contains("width=\""), "{id} missing width");
        assert!(svg.contains("height=\""), "{id} missing height");
        assert!(
            !svg.to_ascii_lowercase().contains("<image"),
            "{id} must not embed raster <image>"
        );
        assert!(
            !svg.to_ascii_lowercase().contains("<text"),
            "{id} must not depend on external fonts via <text>"
        );
    }
}

#[test]
fn unknown_system_returns_none() {
    assert!(SystemLogo::of("unknown-console", gpui_kit::rems(8.), gpui_kit::rems(4.)).is_none());
    assert!(SystemLogo::of("ps2", gpui_kit::rems(8.), gpui_kit::rems(4.)).is_some());
    assert!(SystemLogo::raw_svg("ps2").is_some());
    assert!(SystemLogo::raw_svg("unknown-console").is_none());
}
