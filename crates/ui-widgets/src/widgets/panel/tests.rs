use super::*;
#[test]
fn bounded_columns_even_when_sidebar_resizes() {
    let p = Panel {
        tiles: (1..=3)
            .map(|span| Tile {
                span,
                ..Tile::new(Source::Random)
            })
            .collect(),
        ..Default::default()
    };
    for w in [3., 9., 12., 18., 24., 37., 60., 120., 300.] {
        let widths = layout(&p, w);
        assert!(widths.iter().all(|&v| v > 0. && v <= w));
        assert!(widths.is_sorted());
        assert!((1..=8).contains(&columns(w)));
        if columns(w) == 1 {
            assert_eq!(widths[0], widths[2]);
        }
    }
}
