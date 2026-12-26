use super::*;

#[test]
fn mark_svg_injects_intrinsic_size() {
    let svg = mark_svg();
    assert!(svg.starts_with(r#"<svg width="128" height="128" "#));
}

#[test]
fn wordmark_svg_tints_current_color_and_sets_size() {
    let svg = wordmark_svg("#f3eff8");
    assert!(svg.starts_with(r#"<svg width="176" height="80" "#));
    assert!(!svg.contains("currentColor"));
    assert!(svg.contains(r##"fill="#f3eff8""##));
}

#[test]
fn hsla_to_rgb_formats_extremes() {
    assert_eq!(
        hsla_to_rgb(Hsla {
            h: 0.0,
            s: 0.0,
            l: 1.0,
            a: 1.0
        }),
        (255, 255, 255)
    );
    assert_eq!(
        hsla_to_rgb(Hsla {
            h: 0.0,
            s: 0.0,
            l: 0.0,
            a: 1.0
        }),
        (0, 0, 0)
    );
}
