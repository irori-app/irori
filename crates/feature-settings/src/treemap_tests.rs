use super::*;

const EPS: f32 = 1e-4;

fn overlaps(a: &Rect, b: &Rect) -> bool {
    a.x + EPS < b.x + b.w && b.x + EPS < a.x + a.w && a.y + EPS < b.y + b.h && b.y + EPS < a.y + a.h
}

fn check(values: &[f64], width: f64, height: f64) -> Vec<Rect> {
    let rects = squarify(values, width, height);
    assert_eq!(rects.len(), values.len());
    let total: f64 = values.iter().filter(|v| **v > 0.).sum();
    let mut covered = 0.;
    for (rect, value) in rects.iter().zip(values) {
        assert!(rect.x >= -EPS && rect.y >= -EPS, "{rect:?}");
        assert!(
            rect.x + rect.w <= 1. + EPS && rect.y + rect.h <= 1. + EPS,
            "{rect:?}"
        );
        let share = (*value).max(0.) / total;
        assert!(
            (rect.w * rect.h - share as f32).abs() < 1e-3,
            "{rect:?} should cover {share}"
        );
        covered += rect.w * rect.h;
    }
    assert!((covered - 1.).abs() < 1e-3, "covers {covered}");
    for (i, a) in rects.iter().enumerate() {
        for b in &rects[i + 1..] {
            assert!(!overlaps(a, b), "{a:?} overlaps {b:?}");
        }
    }
    rects
}

#[test]
fn areas_follow_the_values_and_fill_the_bounds() {
    check(&[6., 6., 4., 3., 2., 2., 1.], 6., 4.);
    check(&[120., 80., 45., 30., 12., 5., 2., 1., 0.5], 16., 9.);
    check(&[1.], 3., 1.);
}

#[test]
fn equal_values_in_a_square_make_a_grid() {
    let rects = check(&[1., 1., 1., 1.], 1., 1.);
    for r in rects {
        assert!((r.w - 0.5).abs() < EPS && (r.h - 0.5).abs() < EPS, "{r:?}");
    }
}

#[test]
fn tiles_stay_close_to_square() {
    let values: Vec<f64> = (1..=20).rev().map(f64::from).collect();
    let rects = check(&values, 16., 9.);
    for r in &rects {
        let (w, h) = (r.w * 16., r.h * 9.);
        assert!(w.max(h) / w.min(h) < 4.5, "{r:?}");
    }
}

#[test]
fn empty_values_get_empty_rectangles() {
    let rects = squarify(&[0., 5., -1.], 2., 1.);
    assert_eq!(rects[0].w * rects[0].h, 0.);
    assert_eq!(rects[2].w * rects[2].h, 0.);
    assert!((rects[1].w - 1.).abs() < EPS && (rects[1].h - 1.).abs() < EPS);
    assert!(squarify(&[], 1., 1.).is_empty());
    assert!(squarify(&[0.], 1., 1.)[0].w == 0.);
}
