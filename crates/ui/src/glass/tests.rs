use super::*;

const FROSTED: Option<Frost> = Some(Frost {
    on: true,
    opacity: Some(0xc2),
});
const UNFROSTED: Option<Frost> = Some(Frost {
    on: false,
    opacity: Some(0xc2),
});

#[test]
fn off_is_always_opaque() {
    assert_eq!(resolve_for(Translucency::Off, FROSTED), Glass::Opaque);
    assert_eq!(
        window_background(Glass::Opaque),
        WindowBackgroundAppearance::Opaque
    );
}

#[test]
fn explicit_levels_need_only_a_backdrop() {
    let blurred = BACKDROP.is_some_and(|b| b.blurs);
    let expected = |g| if BACKDROP.is_some() { g } else { Glass::Opaque };
    assert_eq!(
        resolve_for(Translucency::Subtle, FROSTED),
        expected(Glass::Subtle { blurred })
    );
    assert_eq!(
        resolve_for(Translucency::Strong, UNFROSTED),
        expected(Glass::Strong { blurred })
    );
}

#[test]
fn auto_needs_a_backdrop_that_turns_on_by_itself() {
    let want = match *BACKDROP {
        Some(b) if b.automatic => Glass::Subtle { blurred: b.blurs },
        _ => Glass::Opaque,
    };
    assert_eq!(resolve_for(Translucency::Auto, None), want);
    let no_opacity = Some(Frost {
        on: true,
        opacity: None,
    });
    assert_eq!(resolve_for(Translucency::Auto, no_opacity), want);
}

#[test]
fn auto_takes_the_desktops_opacity() {
    let want = match *BACKDROP {
        Some(b) if b.automatic => Glass::Desktop { opacity: 0xc2 },
        _ => Glass::Opaque,
    };
    assert_eq!(resolve_for(Translucency::Auto, FROSTED), want);
}

#[test]
fn the_desktops_opacity_is_the_chromes_in_either_mode() {
    let glass = Glass::Desktop { opacity: 0x99 };
    assert_eq!(glass.chrome_alpha(true), 0.6);
    assert_eq!(glass.chrome_alpha(false), 0.6);
    assert_eq!(glass.page_alpha(true), 1.0);
    assert!(glass.is_translucent());
}

#[test]
fn auto_stays_opaque_when_the_desktop_turned_frosting_off() {
    assert_eq!(resolve_for(Translucency::Auto, UNFROSTED), Glass::Opaque);
}

#[test]
fn chrome_is_clearer_than_pages_and_light_keeps_more_body() {
    for blurred in [true, false] {
        let (subtle, strong) = (Glass::Subtle { blurred }, Glass::Strong { blurred });
        for glass in [subtle, strong] {
            for dark in [true, false] {
                assert!(glass.chrome_alpha(dark) < glass.page_alpha(dark));
            }
            assert!(glass.chrome_alpha(false) > glass.chrome_alpha(true));
        }
        assert!(strong.chrome_alpha(true) < subtle.chrome_alpha(true));
        assert_eq!(subtle.page_alpha(true), 1.0);
    }
    assert_eq!(Glass::Opaque.chrome_alpha(true), 1.0);
}

#[test]
fn surfaces_keep_more_body_without_blur() {
    for dark in [true, false] {
        for (clear, plain) in [
            (
                Glass::Subtle { blurred: true },
                Glass::Subtle { blurred: false },
            ),
            (
                Glass::Strong { blurred: true },
                Glass::Strong { blurred: false },
            ),
        ] {
            assert!(plain.chrome_alpha(dark) > clear.chrome_alpha(dark));
            assert!(plain.page_alpha(dark) >= clear.page_alpha(dark));
        }
    }
}
