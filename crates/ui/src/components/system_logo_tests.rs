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

fn max_xml_element_depth(xml: &str) -> usize {
    let bytes = xml.as_bytes();
    let mut i = 0usize;
    let mut depth = 0usize;
    let mut max_depth = 0usize;
    while let Some(&b) = bytes.get(i) {
        if b != b'<' {
            i += 1;
            continue;
        }
        if bytes.get(i..i + 4) == Some(b"<!--") {
            if let Some(tail) = xml.get(i + 4..)
                && let Some(rel) = tail.find("-->")
            {
                i += 4 + rel + 3;
                continue;
            }
            break;
        }
        let Some(&next) = bytes.get(i + 1) else {
            break;
        };
        if next == b'?' || next == b'!' {
            while bytes.get(i).is_some_and(|&c| c != b'>') {
                i += 1;
            }
            i += 1;
            continue;
        }
        let is_closing = next == b'/';
        let mut j = i + 1;
        let mut quote: Option<u8> = None;
        while let Some(&c) = bytes.get(j) {
            if let Some(q) = quote {
                if c == q {
                    quote = None;
                }
            } else if c == b'"' || c == b'\'' {
                quote = Some(c);
            } else if c == b'>' {
                break;
            }
            j += 1;
        }
        if is_closing {
            depth = depth.saturating_sub(1);
        } else {
            let mut k = j;
            while k > i + 1 && bytes.get(k - 1).is_some_and(u8::is_ascii_whitespace) {
                k -= 1;
            }
            let self_closing = bytes.get(k.saturating_sub(1)) == Some(&b'/');
            let elem_depth = depth + 1;
            max_depth = max_depth.max(elem_depth);
            if !self_closing {
                depth = elem_depth;
            }
        }
        i = j + 1;
    }
    max_depth
}

#[inline(never)]
fn with_tight_stack<R>(frames: usize, f: &mut Option<impl FnOnce() -> R>) -> R {
    let mut pad = [0xA5u8; 16 * 1024];
    std::hint::black_box(&mut pad);
    let out = if frames > 0 {
        with_tight_stack(frames - 1, f)
    } else {
        (f.take().expect("callback present"))()
    };
    assert_eq!(std::hint::black_box(&pad)[0], 0xA5);
    out
}

fn build_deep_clipped_svg(depth: usize) -> String {
    let mut svg = String::from(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64"><defs>"#,
    );
    for idx in 0..depth {
        svg.push_str(&format!(
            r#"<clipPath id="cp{idx}"><path d="M 1,1 C 20,0 44,0 63,1 C 64,20 64,44 63,63 C 44,64 20,64 1,63 Z"/></clipPath>"#
        ));
    }
    svg.push_str("</defs>");
    for idx in 0..depth {
        svg.push_str(&format!(
            r##"<g clip-path="url(#cp{idx})"><path fill="#006a1b" d="M 2,2 H 4 V 4 H 2 Z"/>"##
        ));
    }
    svg.push_str(r##"<path fill="#00c832" d="M 8,8 H 56 V 56 H 8 Z"/>"##);
    for _ in 0..depth {
        svg.push_str("</g>");
    }
    svg.push_str("</svg>");
    svg
}

#[test]
fn every_system_logo_stays_within_svg_nesting_ceiling_and_renders_on_512k_stack() {
    let svgs = crate::theme::unpack_zstd_bundle(SYSTEM_LOGOS_ZST)
        .expect("system logos bundle decompresses");
    assert_eq!(svgs.len(), LOGO_IDS.len());
    for (&id, raw) in LOGO_IDS.iter().zip(svgs.iter()) {
        let svg = std::str::from_utf8(raw).expect("UTF-8 SVG");
        let depth = max_xml_element_depth(svg);
        assert!(
            depth <= irori_packs::svg_guard::MAX_SVG_DEPTH,
            "{id} XML depth {depth} exceeds MAX_SVG_DEPTH ({})",
            irori_packs::svg_guard::MAX_SVG_DEPTH
        );
    }

    // Exercise the exact `Image::to_image_data` background decode path used by
    // `Settings -> Emulators` on a 512 KiB worker stack matching macOS Grand
    // Central Dispatch global queue worker threads.
    let handle = std::thread::Builder::new()
        .name("macos-gcd-512k".into())
        .stack_size(512 * 1024)
        .spawn(move || {
            let renderer = gpui::SvgRenderer::new(Arc::new(()));
            for (&id, raw) in LOGO_IDS.iter().zip(svgs.iter()) {
                let base = std::str::from_utf8(raw).expect("UTF-8 SVG");
                let light_bytes = base.replace("currentColor", "#18181b").into_bytes();
                let dark_bytes =
                    lift_dark_svg_fills(&base.replace("currentColor", "#f4f4f5"), "#f4f4f5")
                        .into_bytes();
                for (mode, payload) in [("light", light_bytes), ("dark", dark_bytes)] {
                    let img = Image::from_bytes(ImageFormat::Svg, payload);
                    let rendered = img
                        .to_image_data(renderer.clone())
                        .unwrap_or_else(|e| panic!("{id} ({mode}) failed to rasterize: {e:#}"));
                    let size = rendered.size(0);
                    assert!(
                        i32::from(size.width) > 0 && i32::from(size.height) > 0,
                        "{id} ({mode}) rendered empty size {size:?}"
                    );
                }
            }

            // Also reserve 320 KiB of caller frames so < 192 KiB remains before
            // the guard page, leaving safe startup headroom across Linux, macOS,
            // and Windows while proving `SvgRenderer` switches onto a grown stack.
            let deep = build_deep_clipped_svg(50);
            let mut cb = Some(move || {
                let rendered = Image::from_bytes(ImageFormat::Svg, deep.into_bytes())
                    .to_image_data(renderer)
                    .expect("50-deep clipped SVG rasterizes on tight 512 KiB stack");
                assert_eq!(i32::from(rendered.size(0).width), 128);
            });
            with_tight_stack(20, &mut cb);
        })
        .expect("spawn 512 KiB worker thread");
    handle
        .join()
        .expect("all bundled system logos rasterize on a 512 KiB worker stack");
}

#[test]
fn on_dark_surface_and_radius_defaults_and_distinct_cache_keys() {
    let mut logo =
        SystemLogo::of("switch2", gpui_kit::rems(2.), gpui_kit::rems(2.)).expect("switch2 bundled");
    assert!(!logo.on_dark_surface);
    assert!(logo.radius.is_none());
    logo.on_dark_surface = true;
    logo.radius = Some(gpui_kit::rems(0.25));
    assert!(logo.on_dark_surface);
    assert_eq!(logo.radius, Some(gpui_kit::rems(0.25)));

    let (light_key, ..) = cache_key(gpui_kit::rgb(0x181a1f).into(), false);
    let (dark_key, ..) = cache_key(gpui_kit::rgb(0xf1f3f5).into(), true);
    assert_ne!(light_key, dark_key);
}
