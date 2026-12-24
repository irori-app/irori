use super::*;

#[test]
fn curated_accent_options_include_default_and_twelve_hues() {
    let opts = accent_options();
    assert_eq!(opts.len(), 13);
    assert_eq!(opts[0], None);
    assert!(opts[1..].iter().all(Option::is_some));
}

#[test]
fn overrides_apply_accent_backdrop_and_ordered_shelves() {
    let base = Theme::default();
    let mut shelves = base.shelves.clone();
    assert_eq!(shelves, vec![ShelfKind::Installed]);

    toggle_shelf_in_list(&mut shelves, ShelfKind::Systems);
    toggle_shelf_in_list(&mut shelves, ShelfKind::Favourites);
    assert_eq!(
        shelves,
        vec![
            ShelfKind::Favourites,
            ShelfKind::Installed,
            ShelfKind::Systems,
        ]
    );
    toggle_shelf_in_list(&mut shelves, ShelfKind::Favourites);
    assert!(!shelves.contains(&ShelfKind::Favourites));

    let accent = Some(Rgb([0xff, 0x8a, 0x3d]));
    let applied =
        apply_appearance_overrides(base.clone(), accent, Some("gradient"), Some(&shelves));
    assert_eq!(applied.palette.accent, accent);
    assert!(matches!(applied.background, Background::Gradient { .. }));
    assert_eq!(applied.shelves, shelves);

    let solid = apply_appearance_overrides(base, None, Some("solid"), None);
    assert_eq!(solid.background, Background::Solid);
}

#[test]
fn gradients_follow_the_theme_colours() {
    let mut theme = Theme::default();
    theme.palette.background = Some(Rgb([0xf3, 0xed, 0xe2]));
    let Background::Gradient { from, to, .. } = gradient_for(&theme) else {
        panic!("a gradient");
    };
    assert_eq!(from, Rgb([0xf3, 0xed, 0xe2]));
    assert!(to.hsla().l > 0.5, "light themes get a light gradient");
}
