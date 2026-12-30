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
    assert!(SystemLogo::aspect_ratio("unknown-console").is_none());
}

#[test]
fn aspect_ratio_and_dark_fill_lifting_keep_console_logos_legible() {
    for &id in LOGO_IDS {
        let ratio = SystemLogo::aspect_ratio(id).unwrap_or_else(|| panic!("missing aspect: {id}"));
        assert!(
            ratio.is_finite() && ratio > 0.2 && ratio < 20.0,
            "{id}: {ratio}"
        );
    }
    let n64 = SystemLogo::aspect_ratio("n64").expect("n64 aspect");
    assert!(n64 > 6.0 && n64 < 8.0, "n64 wordmark aspect={n64}");

    let sample = r##"<svg bordercolor="#000000"><path style="fill:#0124a6;stroke:#000000"/><path fill="#ff2d1e"/><path style="fill:#231f20"/></svg>"##;
    let lifted = lift_dark_svg_fills(sample, "#f5f5f5");
    // Metadata bordercolor and black stroke outlines stay untouched.
    assert!(lifted.contains(r##"bordercolor="#000000""##), "{lifted}");
    assert!(lifted.contains("stroke:#000000"), "{lifted}");
    // Bright red accent stays untouched.
    assert!(lifted.contains(r##"fill="#ff2d1e""##), "{lifted}");
    // Dark neutral fill maps to foreground ink.
    assert!(lifted.contains("fill:#f5f5f5"), "{lifted}");
    // Dark navy N64 fill is lifted to a legible bright blue instead of raw #0124a6.
    assert!(!lifted.contains("#0124a6"), "{lifted}");
}

/// Deepest nesting of `<g>` elements in an SVG document.
fn max_group_depth(svg: &str) -> usize {
    let mut depth = 0usize;
    let mut deepest = 0usize;
    let mut rest = svg;
    while let Some(open) = rest.find('<') {
        rest = &rest[open + 1..];
        let Some(close) = rest.find('>') else { break };
        let tag = &rest[..close];
        rest = &rest[close + 1..];
        if tag.starts_with('!') || tag.starts_with('?') {
            continue;
        }
        let closing = tag.starts_with('/');
        let body = tag.trim_start_matches('/').trim();
        let name = body
            .split(|c: char| c.is_ascii_whitespace() || c == '/')
            .next()
            .unwrap_or("");
        if !name.eq_ignore_ascii_case("g") {
            continue;
        }
        if closing {
            depth = depth.saturating_sub(1);
        } else if !tag.trim_end().ends_with('/') {
            depth += 1;
            deepest = deepest.max(depth);
        }
    }
    deepest
}

#[test]
fn every_system_logo_is_shallow_enough_for_the_background_svg_rasterizer() {
    // GPUI rasterizes SVG images on a 512 KiB background executor stack and
    // resvg recurses once per nested `<g>`. `scummvm.svg`'s 16-deep group chain
    // overflowed that stack and crashed the Emulators settings page (#1228).
    const MAX_GROUP_DEPTH: usize = 12;
    let svgs = crate::theme::unpack_zstd_bundle(SYSTEM_LOGOS_ZST)
        .expect("system logos bundle decompresses");
    for (&id, raw) in LOGO_IDS.iter().zip(svgs.iter()) {
        let svg = std::str::from_utf8(raw).expect("UTF-8 SVG");
        let depth = max_group_depth(svg);
        assert!(
            depth <= MAX_GROUP_DEPTH,
            "{id}: nested <g> depth {depth} exceeds {MAX_GROUP_DEPTH}"
        );
    }
}
