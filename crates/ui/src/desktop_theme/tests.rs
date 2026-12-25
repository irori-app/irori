use super::*;

/// Windows' default blue and its shades, as `UISettings` gives them.
const WINDOWS_BLUE: u32 = 0x0078d4;
const LIGHTER: [u32; 3] = [0x429ce3, 0x76b9ed, 0x99ebff];
const DARKER: [u32; 3] = [0x005a9e, 0x004275, 0x001a68];

fn shades(accent: u32, more: [u32; 3]) -> Vec<Rgba> {
    std::iter::once(accent).chain(more).map(rgb).collect()
}

fn irori(name: &str) -> ThemeConfig {
    let doc: serde_json::Value =
        serde_json::from_str(include_str!("../../../../assets/themes/irori.json")).unwrap();
    let theme = doc["themes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == name)
        .unwrap();
    serde_json::from_value(theme.clone()).unwrap()
}

fn least(color: Rgba, surfaces: &[Hsla]) -> f32 {
    surfaces
        .iter()
        .map(|s| contrast(color.into(), *s))
        .fold(f32::INFINITY, f32::min)
}

#[test]
fn the_first_shade_that_reads_is_the_one() {
    for (surface, more) in [(0x1c1c1c, LIGHTER), (0xf3f3f3, DARKER)] {
        let surfaces = [rgb(surface).into()];
        let shades = shades(WINDOWS_BLUE, more);
        let picked = pick_shade(&shades, &surfaces).unwrap();
        let at = shades.iter().position(|s| *s == picked).unwrap();
        assert!(least(picked, &surfaces) >= TEXT, "{surface:06x}");
        for earlier in &shades[..at] {
            assert!(least(*earlier, &surfaces) < TEXT, "{surface:06x}");
        }
    }
}

#[test]
fn an_accent_that_reads_needs_no_shade() {
    let surfaces = [rgb(0xffffff).into()];
    let shades = shades(0x005a9e, LIGHTER);
    assert_eq!(pick_shade(&shades, &surfaces), Some(rgb(0x005a9e)));
}

#[test]
fn with_no_shade_that_reads_the_closest_is_picked() {
    // Every shade lighter, on white: the darkest of them comes closest.
    let surfaces = [rgb(0xffffff).into()];
    let shades = shades(0x76b9ed, [0x99ebff, 0xc0f0ff, 0xe0f8ff]);
    assert_eq!(pick_shade(&shades, &surfaces), Some(rgb(0x76b9ed)));
    assert_eq!(pick_shade(&[], &surfaces), None);
}

#[test]
fn a_dark_theme_takes_windows_lighter_shade() {
    let base = irori("Irori Night");
    let accent = Accent {
        shades: shades(WINDOWS_BLUE, LIGHTER),
        selection: None,
    };
    let theme = system_accented(&base, &accent).unwrap();
    let primary = parse(&theme.colors.primary).unwrap();
    assert_ne!(primary, rgb(WINDOWS_BLUE).into());
    let wanted: Vec<Hsla> = LIGHTER.map(|c| rgb(c).into()).to_vec();
    assert!(wanted.contains(&primary), "{primary:?}");
}

#[test]
fn the_systems_highlight_is_used_where_text_reads_on_it() {
    let base = irori("Irori Day");
    let blue = shades(WINDOWS_BLUE, DARKER);
    // macOS's light highlight for its blue accent.
    let accent = Accent {
        shades: blue.clone(),
        selection: Some(rgb(0xb3d7ff)),
    };
    let theme = system_accented(&base, &accent).unwrap();
    assert_eq!(parse(&theme.colors.selection), Some(rgb(0xb3d7ff).into()));

    // Irori Day's dark text can't be read on a near-black highlight.
    let unreadable = Accent {
        shades: blue,
        selection: Some(rgb(0x101010)),
    };
    let theme = system_accented(&base, &unreadable).unwrap();
    assert_ne!(parse(&theme.colors.selection), Some(rgb(0x101010).into()));
}

/// Windows 11's "Night sky" and "Desert" contrast themes.
fn night_sky() -> ContrastColors {
    ContrastColors {
        window: rgb(0x000000),
        window_text: rgb(0xffffff),
        highlight: rgb(0xd6b4fd),
        highlight_text: rgb(0x2b2b2b),
        hotlight: rgb(0x8080ff),
        gray_text: rgb(0xa6a6a6),
        button_face: rgb(0x000000),
        button_text: rgb(0xffffff),
    }
}

fn desert() -> ContrastColors {
    ContrastColors {
        window: rgb(0xfffaef),
        window_text: rgb(0x3d3d3d),
        highlight: rgb(0x903909),
        highlight_text: rgb(0xfff5e3),
        hotlight: rgb(0x1c5e75),
        gray_text: rgb(0x676767),
        button_face: rgb(0xfffaef),
        button_text: rgb(0x202020),
    }
}

#[test]
fn high_contrast_is_the_systems_colours() {
    for (system, dark) in [(night_sky(), true), (desert(), false)] {
        let theme = high_contrast(&system).unwrap();
        let c = &theme.colors;
        assert_eq!(theme.mode.is_dark(), dark);
        assert_eq!(parse(&c.background), Some(system.window.into()));
        assert_eq!(parse(&c.foreground), Some(system.window_text.into()));
        assert_eq!(parse(&c.border), Some(system.window_text.into()));
        assert_eq!(parse(&c.input), Some(system.window_text.into()));
        assert_eq!(parse(&c.primary), Some(system.highlight.into()));
        assert_eq!(
            parse(&c.primary_foreground),
            Some(system.highlight_text.into())
        );
        assert_eq!(parse(&c.link), Some(system.hotlight.into()));
        // Selections are drawn under the page's text, so the highlight
        // is opaque only where that text reads on it.
        let selection = parse(&c.selection).unwrap();
        let opaque = contrast(system.window_text.into(), system.highlight.into());
        if opaque >= TEXT_CONTRAST {
            assert_eq!(selection, system.highlight.into());
        } else {
            assert_eq!(
                Hsla {
                    a: 1.0,
                    ..selection
                },
                system.highlight.into()
            );
            assert!(selection.a < 1.0);
        }
    }
}

#[test]
fn high_contrast_holds_what_the_system_leaves_unreadable() {
    // A home-made theme whose link colour vanishes on its window.
    let system = ContrastColors {
        hotlight: rgb(0x101010),
        highlight_text: rgb(0x000000),
        ..night_sky()
    };
    let theme = high_contrast(&system).unwrap();
    let c = &theme.colors;
    let background = rgb(0x000000).into();
    let link = parse(&c.link).unwrap();
    assert!(contrast(link, background) >= TEXT_CONTRAST, "{link:?}");
    let primary = parse(&c.primary).unwrap();
    let on_primary = parse(&c.primary_foreground).unwrap();
    assert!(contrast(on_primary, primary) >= TEXT_CONTRAST);
}
