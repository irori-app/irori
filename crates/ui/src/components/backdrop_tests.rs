use super::*;

fn grey(v: u8) -> Hsla {
    srgb([v, v, v])
}

#[test]
fn dark_art_on_a_dark_theme_shows_fully() {
    let w = strongest_legible_weight(
        grey(15),
        &[grey(250), grey(161)],
        [[0, 0, 0], [40, 30, 50]],
        0.5,
    );
    assert_eq!(w, 0.5);
}

#[test]
fn bright_art_is_held_back_until_muted_text_reads() {
    let (bg, inks) = (grey(15), [grey(250), grey(161)]);
    let tones = [[10, 10, 10], [255, 255, 255]];
    let w = strongest_legible_weight(bg, &inks, tones, 0.5);
    assert!(w > 0. && w < 0.5, "{w}");
    let surface = over(srgb(tones[1]).opacity(w), bg);
    assert!(contrast(inks[1], surface) >= TEXT_CONTRAST);
    let stronger = over(srgb(tones[1]).opacity(w + WEIGHT_STEP), bg);
    assert!(contrast(inks[1], stronger) < TEXT_CONTRAST);
}

/// Every channel of `a` laid over `bg` at `w` lies between the two: an
/// opacity blend never brightens, saturates or adds contrast beyond its
/// inputs.
fn between(art: [u8; 3], bg: Hsla, w: f32) -> bool {
    let (a, b, s) = (
        srgb(art).to_rgb(),
        bg.to_rgb(),
        over(srgb(art).opacity(w), bg).to_rgb(),
    );
    [(a.r, b.r, s.r), (a.g, b.g, s.g), (a.b, b.b, s.b)]
        .iter()
        .all(|(a, b, s)| *s >= a.min(*b) - 1e-3 && *s <= a.max(*b) + 1e-3)
}

#[test]
fn strength_and_dim_only_weaken_light_art() {
    // White art over Irori Night's page: strength and dim take weight
    // away, and nothing shows light art brighter than the art itself.
    let (bg, inks) = (grey(15), [grey(250), grey(161)]);
    let tones = [[200, 200, 200], [255, 255, 255]];
    let full = legible_weight_at(bg, &inks, tones, MAX_WEIGHT[0], 1.);
    let mut last = full;
    for strength in [1., 0.9, 0.75, 0.6, 0.5, 0.25, 0.1, 0.] {
        let legible = legible_weight_at(bg, &inks, tones, MAX_WEIGHT[0], strength);
        assert!(legible <= last + 1e-6, "strength {strength}");
        last = legible;
        let mut dimmed = legible;
        for dim in [0., 0.25, 0.5, 1.] {
            let w = shown_weight(legible, dim);
            assert!(w <= dimmed + 1e-6 && w <= full, "dim {dim}");
            assert!(between(tones[1], bg, w));
            for ink in inks {
                let surface = over(srgb(tones[1]).opacity(w), bg);
                assert!(contrast(ink, surface) >= TEXT_CONTRAST, "{strength} {dim}");
            }
            dimmed = w;
        }
    }
    assert_eq!(shown_weight(0.5, 1.), 0.);
    assert_eq!(shown_weight(0.5, 2.), 0., "dim past 100 % clamps");
    assert_eq!(shown_weight(0.5, -1.), 0.5, "no dim never adds");
}

#[test]
fn art_that_no_weight_keeps_legible_is_left_out() {
    // Muted text barely reads on the bare page; any black over it fails.
    let w = strongest_legible_weight(grey(255), &[grey(118)], [[0, 0, 0], [0, 0, 0]], 0.36);
    assert_eq!(w, 0.);
}

#[test]
fn panel_backed_allows_stronger_bright_art_while_keeping_foreground_legible() {
    let (bg, fg, muted) = (grey(15), grey(250), grey(161));
    let tones = [[10, 10, 10], [255, 255, 255]];
    let open = strongest_legible_weight(bg, &[fg, muted], tones, MAX_WEIGHT[0]);
    let panel_backed = strongest_legible_weight(bg, &[fg], tones, MAX_WEIGHT[0]);
    assert!(
        panel_backed > open,
        "panel_backed ({panel_backed}) should show bright art more strongly than open ({open})"
    );
    let brightest = over(srgb(tones[1]).opacity(panel_backed), bg);
    assert!(contrast(fg, brightest) >= TEXT_CONTRAST);
}

#[test]
fn light_theme_panel_backed_raises_art_visibility_while_keeping_wcag_aa() {
    let (bg, fg) = (grey(245), grey(23));
    let mid_tones = [[70, 80, 95], [220, 225, 235]];
    let old_cap = strongest_legible_weight(bg, &[fg], mid_tones, MAX_WEIGHT[1]);
    let lifted = strongest_legible_weight(bg, &[fg], mid_tones, PANEL_MAX_WEIGHT[1]);
    assert!(
        lifted > old_cap + 0.10,
        "expected light panel_backed weight ({lifted}) > old cap ({old_cap})"
    );
    for tone in mid_tones {
        let surface = over(srgb(tone).opacity(lifted), bg);
        assert!(
            contrast(fg, surface) >= TEXT_CONTRAST,
            "WCAG AA contrast failed on light panel-backed surface"
        );
    }
    assert_eq!(
        ambient_blur_for(LibraryBackgroundBlur::Soft),
        AmbientBlur::Soft
    );
    assert_eq!(
        ambient_blur_for(LibraryBackgroundBlur::Standard),
        AmbientBlur::Standard
    );
    assert_eq!(
        ambient_blur_for(LibraryBackgroundBlur::Sharp),
        AmbientBlur::Sharp
    );
}

#[test]
fn backdrop_builder_sets_no_fade_and_previous_url() {
    let default_bd = ArtBackdrop::new(Some("https://example.invalid/a.jpg"));
    assert!(default_bd.opacity.is_none());
    assert!(default_bd.previous_url.is_none());

    let crossfade_bd = ArtBackdrop::new(Some("https://example.invalid/b.jpg"))
        .previous(Some("https://example.invalid/a.jpg"))
        .no_fade();
    assert_eq!(crossfade_bd.opacity, Some(1.));
    assert_eq!(
        crossfade_bd.previous_url.as_deref(),
        Some("https://example.invalid/a.jpg")
    );
}
