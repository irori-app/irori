use super::*;

#[test]
fn mark_svg_injects_intrinsic_size() {
    let svg = inject_mark_size(r#"<svg viewBox="0 0 1024 1024"/>"#);
    assert!(svg.starts_with(r#"<svg width="128" height="128" "#));
    assert_eq!(
        inject_mark_size(r#"<svg width="64" height="64"/>"#),
        r#"<svg width="64" height="64"/>"#
    );
}

#[test]
fn wordmark_svg_tints_current_color_and_sets_size() {
    let svg = tint_wordmark_svg(
        r#"<svg viewBox="0 0 488 221"><path fill="currentColor"/></svg>"#,
        "#f3eff8",
    );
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
