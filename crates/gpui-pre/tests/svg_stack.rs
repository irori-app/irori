use std::sync::Arc;

use gpui::{DevicePixels, Image, ImageFormat, Size, SvgRenderer};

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

#[test]
fn svg_renderer_grows_stack_on_512k_worker_thread() {
    let svg = build_deep_clipped_svg(50);
    let handle = std::thread::Builder::new()
        .name("macos-gcd-512k".into())
        .stack_size(512 * 1024)
        .spawn(move || {
            // Burn 320 KiB in 16 KiB by-reference frames so < 192 KiB remains
            // before entering `SvgRenderer`, leaving safe startup headroom on
            // Linux, macOS, and Windows while still overflowing without growth.
            let renderer = SvgRenderer::new(Arc::new(()));
            let mut cb = Some(move || {
                let image = Image::from_bytes(ImageFormat::Svg, svg.into_bytes())
                    .to_image_data(renderer)
                    .expect("deeply nested SVG rasterizes on 512 KiB worker stack");
                assert_eq!(image.size(0), Size::new(DevicePixels(128), DevicePixels(128)));
            });
            with_tight_stack(20, &mut cb);
        })
        .expect("spawn 512 KiB worker thread");
    handle
        .join()
        .expect("512 KiB worker thread did not overflow");
}
