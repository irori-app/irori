use std::collections::BTreeSet;

use gpui_kit::TestAppContext;
use gpui_kit::component::ActiveTheme as _;

use super::*;
use crate::desktop_theme;

fn setup(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        install(cx);
    });
}

fn prefs(theme: ThemePreference, name: &str) -> UiPrefs {
    UiPrefs {
        theme,
        theme_name: name.to_string(),
        ..UiPrefs::default()
    }
}

/// The colour a theme file gives `key`, as GPUI parses it.
fn file_color(name: &str, key: &str) -> gpui_kit::Hsla {
    for json in BUNDLED {
        let doc: serde_json::Value = serde_json::from_str(json).unwrap();
        for t in doc["themes"].as_array().unwrap() {
            if t["name"] == name {
                let raw = t["colors"][key].as_str().unwrap();
                return gpui_kit::component::try_parse_color(raw).unwrap();
            }
        }
    }
    panic!("no theme {name}");
}

#[test]
fn every_bundled_theme_colors_everything_irori_paints() {
    let irori: serde_json::Value = serde_json::from_str(BUNDLED[0]).unwrap();
    let wanted: BTreeSet<&str> = irori["themes"][0]["colors"]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    for json in BUNDLED {
        let doc: serde_json::Value = serde_json::from_str(json).unwrap();
        for t in doc["themes"].as_array().unwrap() {
            let has: BTreeSet<&str> = t["colors"]
                .as_object()
                .unwrap()
                .keys()
                .map(String::as_str)
                .collect();
            let missing: Vec<_> = wanted.difference(&has).collect();
            assert!(missing.is_empty(), "{} lacks {missing:?}", t["name"]);
        }
    }
}

#[gpui_kit::test]
fn a_picked_accent_tints_any_theme_and_stays_legible(cx: &mut TestAppContext) {
    setup(cx);
    for (mode, name) in [
        (ThemePreference::Dark, ""),
        (ThemePreference::Light, ""),
        (ThemePreference::Dark, "Catppuccin Mocha"),
    ] {
        cx.update(|cx| apply(&prefs(mode, name), None, cx));
        let own = cx.read(|cx| cx.theme().primary);
        let picked = UiPrefs {
            accent_color: "#ff2d95".into(),
            ..prefs(mode, name)
        };
        cx.update(|cx| apply(&picked, None, cx));
        cx.read(|cx| {
            let theme = cx.theme();
            assert_ne!(theme.primary, own, "{name} kept its accent");
            let pink = theme.link.to_rgb();
            assert!(pink.r > pink.g && pink.b > pink.g, "{name}: {pink:?}");
            assert!(
                contrast(theme.link, theme.background) >= TEXT_CONTRAST - 0.05,
                "{name}: links don't read"
            );
        });
        // Clearing it brings the theme's own back.
        cx.update(|cx| apply(&prefs(mode, name), None, cx));
        assert_eq!(cx.read(|cx| cx.theme().primary), own);
    }
}

#[gpui_kit::test]
fn a_missing_font_falls_back_to_manrope(cx: &mut TestAppContext) {
    setup(cx);
    let missing = UiPrefs {
        font_family: "No Such Typeface 2049".into(),
        ..UiPrefs::default()
    };
    cx.update(|cx| apply(&missing, None, cx));
    assert_eq!(cx.read(|cx| cx.theme().font_family.clone()), FONT_FAMILY);
    let names = cx.update(font_names);
    assert!(names.iter().any(|n| n.as_ref() == FONT_FAMILY), "{names:?}");
    if let Some(other) = names.iter().find(|n| n.as_ref() != FONT_FAMILY) {
        let picked = UiPrefs {
            font_family: other.to_string(),
            ..UiPrefs::default()
        };
        cx.update(|cx| apply(&picked, None, cx));
        assert_eq!(&cx.read(|cx| cx.theme().font_family.clone()), other);
    }
}

#[gpui_kit::test]
fn every_theme_shows_when_its_mode_is_current(cx: &mut TestAppContext) {
    setup(cx);
    let names = cx.read(theme_names);
    assert!(names.len() >= 17, "{names:?}");
    for (name, dark) in names {
        let mode = if dark {
            ThemePreference::Dark
        } else {
            ThemePreference::Light
        };
        cx.update(|cx| apply(&prefs(mode, &name), None, cx));
        cx.read(|cx| {
            let theme = cx.theme();
            assert_eq!(theme.theme_name(), &name);
            assert_eq!(theme.mode.is_dark(), dark, "{name}");
            assert_eq!(theme.background, file_color(&name, "background"), "{name}");
            assert_eq!(
                theme.sidebar,
                file_color(&name, "sidebar.background"),
                "{name}"
            );
            assert_eq!(theme.font_family.as_ref(), FONT_FAMILY);
        });
    }
}

#[gpui_kit::test]
fn the_other_mode_uses_the_family_sibling(cx: &mut TestAppContext) {
    setup(cx);
    let shown = |cx: &mut TestAppContext, mode, name: &str| {
        cx.update(|cx| apply(&prefs(mode, name), None, cx));
        cx.read(|cx| cx.theme().theme_name().to_string())
    };
    assert_eq!(
        shown(cx, ThemePreference::Dark, "Catppuccin Latte"),
        "Catppuccin Mocha"
    );
    assert_eq!(
        shown(cx, ThemePreference::Light, "Gruvbox Dark"),
        "Gruvbox Light"
    );
    // Tokyo Night has no light theme: Irori's own stands in.
    assert_eq!(
        shown(cx, ThemePreference::Light, "Tokyo Moon"),
        DEFAULT_LIGHT
    );
    assert_eq!(shown(cx, ThemePreference::Dark, ""), DEFAULT_DARK);
}

fn use_omarchy(palette: &str, cx: &mut TestAppContext) {
    cx.update(|cx| set_omarchy(palette, cx));
}

fn set_omarchy(palette: &str, cx: &mut App) {
    let themes = DesktopThemes::single(omarchy::tests::theme(palette).unwrap());
    set_desktop(Desktop::Omarchy, themes, cx);
}

#[gpui_kit::test]
fn omarchy_is_the_default_and_decides_the_mode(cx: &mut TestAppContext) {
    setup(cx);
    use_omarchy(omarchy::tests::LIGHT, cx);
    cx.update(|cx| apply(&prefs(ThemePreference::System, ""), None, cx));
    cx.read(|cx| {
        assert_eq!(cx.theme().theme_name().as_ref(), "Omarchy");
        assert!(!cx.theme().mode.is_dark());
    });
}

#[gpui_kit::test]
fn a_new_omarchy_theme_shows_at_once(cx: &mut TestAppContext) {
    setup(cx);
    let p = prefs(ThemePreference::System, "");
    use_omarchy(omarchy::tests::DARK, cx);
    cx.update(|cx| apply(&p, None, cx));
    let before = cx.read(|cx| cx.theme().background);

    let recoloured = omarchy::tests::DARK.replace("#1a1b26", "#201010");
    use_omarchy(&recoloured, cx);
    cx.update(|cx| apply(&p, None, cx));
    cx.read(|cx| assert_ne!(cx.theme().background, before));

    use_omarchy(omarchy::tests::LIGHT, cx);
    cx.update(|cx| apply(&p, None, cx));
    cx.read(|cx| assert!(!cx.theme().mode.is_dark()));
}

struct Probe(Rc<std::cell::Cell<Option<gpui_kit::Hsla>>>);

impl gpui_kit::Render for Probe {
    fn render(
        &mut self,
        _: &mut Window,
        cx: &mut gpui_kit::Context<Self>,
    ) -> impl gpui_kit::IntoElement {
        self.0.set(Some(cx.theme().background));
        gpui_kit::div()
    }
}

#[gpui_kit::test]
fn an_open_window_redraws_when_omarchy_changes(cx: &mut TestAppContext) {
    setup(cx);
    let p = prefs(ThemePreference::System, "");
    use_omarchy(omarchy::tests::DARK, cx);
    cx.update(|cx| apply(&p, None, cx));

    let drawn = Rc::new(std::cell::Cell::new(None));
    let probe = drawn.clone();
    let (_view, cx) = cx.add_window_view(|_, _| Probe(probe));
    cx.run_until_parked();
    assert_eq!(drawn.get(), cx.read(|cx| Some(cx.theme().background)));

    use_omarchy_in_window(omarchy::tests::LIGHT, cx);
    cx.update(|_, cx| apply(&p, None, cx));
    cx.run_until_parked();
    let light = omarchy::tests::theme(omarchy::tests::LIGHT).unwrap();
    let wanted = gpui_kit::component::try_parse_color(light.colors.background.as_ref().unwrap());
    assert_eq!(drawn.get(), wanted.ok());
}

fn use_omarchy_in_window(palette: &str, cx: &mut gpui_kit::VisualTestContext) {
    cx.update(|_, cx| set_omarchy(palette, cx));
}

#[gpui_kit::test]
fn a_theme_the_user_picked_beats_omarchy(cx: &mut TestAppContext) {
    setup(cx);
    use_omarchy(omarchy::tests::LIGHT, cx);
    cx.update(|cx| apply(&prefs(ThemePreference::Dark, "Tokyo Storm"), None, cx));
    cx.read(|cx| assert_eq!(cx.theme().theme_name().as_ref(), "Tokyo Storm"));
}

#[gpui_kit::test]
fn a_forced_mode_omarchy_is_not_in_gets_irori(cx: &mut TestAppContext) {
    setup(cx);
    use_omarchy(omarchy::tests::LIGHT, cx);
    cx.update(|cx| apply(&prefs(ThemePreference::Dark, ""), None, cx));
    cx.read(|cx| assert_eq!(cx.theme().theme_name().as_ref(), DEFAULT_DARK));
}

#[gpui_kit::test]
fn omarchy_is_not_offered_as_a_theme(cx: &mut TestAppContext) {
    setup(cx);
    use_omarchy(omarchy::tests::DARK, cx);
    let names = cx.read(theme_names);
    assert!(names.iter().all(|(name, _)| name != "Omarchy"), "{names:?}");
}

#[gpui_kit::test]
fn theme_families_expose_palettes_and_short_labels(cx: &mut TestAppContext) {
    setup(cx);
    let families = cx.read(theme_families);
    let cat = families
        .iter()
        .find(|f| f.name.as_ref() == "Catppuccin")
        .expect("Catppuccin family exists");
    let labels: Vec<&str> = cat
        .variants
        .iter()
        .map(|v| v.short_label.as_ref())
        .collect();
    assert_eq!(labels, ["Latte", "Frappe", "Macchiato", "Mocha"]);
    assert_eq!(cat.variants.iter().filter(|v| v.dark).count(), 3);
    assert_eq!(cat.variants.iter().filter(|v| !v.dark).count(), 1);

    let tokyo = families
        .iter()
        .find(|f| f.name.as_ref() == "Tokyo")
        .expect("Tokyo family exists");
    assert_eq!(tokyo.variants.len(), 3);
    assert!(tokyo.variants.iter().all(|v| v.dark));

    let dark_default = cx.read(|cx| default_theme_swatch(true, cx));
    assert!(dark_default.dark);
    assert_eq!(dark_default.name.as_ref(), "");
}

#[gpui_kit::test]
fn sidebar_rows_read_on_omarchy(cx: &mut TestAppContext) {
    use crate::style::{SidebarPalette, TEXT_CONTRAST, contrast};

    setup(cx);
    for palette in [omarchy::tests::DARK, omarchy::tests::LIGHT] {
        use_omarchy(palette, cx);
        cx.update(|cx| apply(&prefs(ThemePreference::System, ""), None, cx));
        cx.read(|cx| {
            let theme = cx.theme();
            let p = SidebarPalette::new(cx);
            assert!(contrast(p.text, theme.sidebar) >= TEXT_CONTRAST - 0.01);
            assert!(contrast(p.selected_text, theme.sidebar_accent) >= TEXT_CONTRAST - 0.01);
        });
    }
}

fn use_wallpaper(file: &str, cx: &mut TestAppContext) {
    let themes = wallpaper::parse(file).unwrap().themes().unwrap();
    cx.update(|cx| set_wallpaper(themes, cx));
}

#[gpui_kit::test]
fn the_wallpapers_colours_beat_the_desktops(cx: &mut TestAppContext) {
    setup(cx);
    let p = prefs(ThemePreference::System, "");
    use_omarchy(omarchy::tests::LIGHT, cx);
    use_wallpaper(wallpaper::tests::PYWAL_DARK, cx);
    cx.update(|cx| apply(&p, None, cx));
    cx.read(|cx| {
        assert_eq!(cx.theme().theme_name().as_ref(), "Wallpaper Dark");
        assert!(cx.theme().mode.is_dark());
        assert_eq!(followed_desktop(cx), Some(Desktop::Wallpaper));
    });

    // Turned off, Omarchy's theme is back.
    cx.update(|cx| {
        cx.remove_global::<WallpaperTheme>();
        apply(&p, None, cx);
    });
    cx.read(|cx| {
        assert_eq!(cx.theme().theme_name().as_ref(), "Omarchy");
        assert_eq!(followed_desktop(cx), Some(Desktop::Omarchy));
    });
}

#[gpui_kit::test]
fn new_wallpaper_colours_show_at_once(cx: &mut TestAppContext) {
    setup(cx);
    let p = prefs(ThemePreference::System, "");
    use_wallpaper(wallpaper::tests::PYWAL_DARK, cx);
    cx.update(|cx| apply(&p, None, cx));
    let before = cx.read(|cx| cx.theme().background);
    let recoloured = wallpaper::tests::PYWAL_DARK.replace("#0f1418", "#201010");
    use_wallpaper(&recoloured, cx);
    cx.update(|cx| apply(&p, None, cx));
    cx.read(|cx| assert_ne!(cx.theme().background, before));
}

#[gpui_kit::test]
fn a_theme_the_user_picked_beats_the_wallpaper(cx: &mut TestAppContext) {
    setup(cx);
    use_wallpaper(wallpaper::tests::PYWAL_DARK, cx);
    cx.update(|cx| apply(&prefs(ThemePreference::Dark, "Tokyo Storm"), None, cx));
    cx.read(|cx| assert_eq!(cx.theme().theme_name().as_ref(), "Tokyo Storm"));
}

#[gpui_kit::test]
fn a_template_in_one_mode_leaves_the_other_to_irori(cx: &mut TestAppContext) {
    setup(cx);
    use_wallpaper(wallpaper::tests::MATUGEN_TEMPLATE, cx);
    cx.update(|cx| apply(&prefs(ThemePreference::System, ""), None, cx));
    cx.read(|cx| {
        assert_eq!(cx.theme().theme_name().as_ref(), "Wallpaper Light");
        assert!(!cx.theme().mode.is_dark());
    });
    cx.update(|cx| apply(&prefs(ThemePreference::Dark, ""), None, cx));
    cx.read(|cx| assert_eq!(cx.theme().theme_name().as_ref(), DEFAULT_DARK));
}

#[test]
fn the_wallpaper_is_followed_only_when_turned_on() {
    let off = UiPrefs {
        wallpaper_colors_file: "~/colours.json".into(),
        ..UiPrefs::default()
    };
    assert_eq!(wallpaper_file(&off), None);
    let on = UiPrefs {
        wallpaper_colors: true,
        ..UiPrefs::default()
    };
    assert_eq!(wallpaper_file(&on), wallpaper::default_file());
    let picked = UiPrefs {
        wallpaper_colors: true,
        ..off
    };
    assert_eq!(
        wallpaper_file(&picked),
        dirs::home_dir().map(|h| h.join("colours.json"))
    );
}

/// GNOME's accent colours, as libadwaita gives them to the portal.
const GNOME_ACCENTS: [u32; 9] = [
    0x3584e4, 0x2190a4, 0x3a944a, 0xc88800, 0xed5b00, 0xe62d42, 0xd56199, 0x9141ac, 0x6f8396,
];

/// A Plasma selection colour or a COSMIC custom accent can be any of these,
/// and some land right on Irori's surfaces.
const HARD_ACCENTS: [u32; 9] = [
    0x000000, 0xffffff, 0x808080, 0x777777, 0x100d18, 0xf8f7fb, 0xffff00, 0x0000ff, 0x1c172c,
];

fn accents() -> impl Iterator<Item = Rgba> {
    GNOME_ACCENTS
        .into_iter()
        .chain(HARD_ACCENTS)
        .map(gpui_kit::rgb)
}

fn portal(accent: u32) -> SystemColors {
    SystemColors::accent(Some(gpui_kit::rgb(accent)))
}

fn use_accent(accent: u32, cx: &mut TestAppContext) -> bool {
    cx.update(|cx| set_accent(&portal(accent), cx))
}

fn no_accent() -> SystemColors {
    SystemColors::accent(None)
}

fn runtime() -> Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap()
}

#[test]
fn the_first_accent_is_waited_for_on_the_ui_thread() {
    let (tx, mut changes) = mpsc::unbounded();
    let blue = portal(0x3584e4);
    tx.unbounded_send(blue.clone()).unwrap();
    assert_eq!(first_accent(&mut changes, &runtime()), Some(blue));
}

#[test]
fn a_slow_portal_only_delays_its_answer() {
    let (tx, mut changes) = mpsc::unbounded();
    assert_eq!(first_accent(&mut changes, &runtime()), None);

    let blue = portal(0x3584e4);
    tx.unbounded_send(blue.clone()).unwrap();
    assert_eq!(changes.try_recv(), Ok(blue));
}

#[test]
fn no_portal_ends_the_wait_at_once() {
    let (tx, mut changes) = mpsc::unbounded::<SystemColors>();
    drop(tx);
    let started = std::time::Instant::now();
    assert_eq!(first_accent(&mut changes, &runtime()), None);
    assert!(started.elapsed() < ACCENT_WAIT);
}

#[gpui_kit::test]
fn the_default_theme_takes_the_desktops_accent(cx: &mut TestAppContext) {
    setup(cx);
    use_accent(0x3584e4, cx);
    for (mode, name) in [
        (ThemePreference::Dark, DEFAULT_DARK),
        (ThemePreference::Light, DEFAULT_LIGHT),
    ] {
        cx.update(|cx| apply(&prefs(mode, ""), None, cx));
        cx.read(|cx| {
            let theme = cx.theme();
            assert_eq!(theme.primary, gpui_kit::rgb(0x3584e4).into(), "{name}");
            assert_eq!(theme.ring, theme.primary, "{name}");
            assert_eq!(theme.theme_name().as_ref(), name);
            assert_eq!(theme.background, file_color(name, "background"));
            assert_eq!(theme.sidebar, file_color(name, "sidebar.background"));
            assert_eq!(followed_desktop(cx), None);
        });
    }
}

#[gpui_kit::test]
fn no_accent_leaves_irori_as_it_is(cx: &mut TestAppContext) {
    setup(cx);
    let p = prefs(ThemePreference::Dark, "");
    cx.update(|cx| apply(&p, None, cx));
    let own = cx.read(|cx| cx.theme().primary);
    assert_eq!(own, file_color(DEFAULT_DARK, "primary.background"));

    assert!(
        !cx.update(|cx| set_accent(&no_accent(), cx)),
        "nothing to change"
    );

    use_accent(0x3584e4, cx);
    cx.update(|cx| apply(&p, None, cx));
    cx.read(|cx| assert_ne!(cx.theme().primary, own));

    assert!(cx.update(|cx| set_accent(&no_accent(), cx)));
    cx.update(|cx| apply(&p, None, cx));
    cx.read(|cx| assert_eq!(cx.theme().primary, own));
}

#[gpui_kit::test]
fn the_same_accent_again_changes_nothing(cx: &mut TestAppContext) {
    setup(cx);
    assert!(use_accent(0x3584e4, cx));
    assert!(!use_accent(0x3584e4, cx));
    assert!(use_accent(0xe62d42, cx));
}

#[gpui_kit::test]
fn an_open_window_redraws_when_the_accent_changes(cx: &mut TestAppContext) {
    struct PrimaryProbe(Rc<std::cell::Cell<Option<gpui_kit::Hsla>>>);

    impl gpui_kit::Render for PrimaryProbe {
        fn render(
            &mut self,
            _: &mut Window,
            cx: &mut gpui_kit::Context<Self>,
        ) -> impl gpui_kit::IntoElement {
            self.0.set(Some(cx.theme().primary));
            gpui_kit::div()
        }
    }

    setup(cx);
    let p = prefs(ThemePreference::Dark, "");
    use_accent(0x3584e4, cx);
    cx.update(|cx| apply(&p, None, cx));

    let drawn = Rc::new(std::cell::Cell::new(None));
    let probe = drawn.clone();
    let (_view, cx) = cx.add_window_view(|_, _| PrimaryProbe(probe));
    cx.run_until_parked();
    assert_eq!(drawn.get(), Some(gpui_kit::rgb(0x3584e4).into()));

    cx.update(|_, cx| {
        set_accent(&portal(0xe62d42), cx);
        apply(&p, None, cx);
    });
    cx.run_until_parked();
    assert_eq!(drawn.get(), Some(gpui_kit::rgb(0xe62d42).into()));
}

#[gpui_kit::test]
fn a_theme_the_user_picked_beats_the_accent(cx: &mut TestAppContext) {
    setup(cx);
    use_accent(0x3584e4, cx);
    // Picking Irori's own by name is how to get its orange back.
    for name in [DEFAULT_DARK, "Tokyo Storm"] {
        cx.update(|cx| apply(&prefs(ThemePreference::Dark, name), None, cx));
        cx.read(|cx| {
            assert_eq!(cx.theme().theme_name().as_ref(), name);
            assert_eq!(cx.theme().primary, file_color(name, "primary.background"));
        });
    }
}

#[gpui_kit::test]
fn picking_the_default_again_brings_the_accent_back(cx: &mut TestAppContext) {
    setup(cx);
    use_accent(0x3584e4, cx);
    cx.update(|cx| apply(&prefs(ThemePreference::Dark, DEFAULT_DARK), None, cx));
    cx.update(|cx| apply(&prefs(ThemePreference::Dark, ""), None, cx));
    cx.read(|cx| assert_eq!(cx.theme().primary, gpui_kit::rgb(0x3584e4).into()));
}

#[gpui_kit::test]
fn a_followed_desktops_theme_beats_the_accent(cx: &mut TestAppContext) {
    setup(cx);
    use_accent(0x3584e4, cx);
    use_omarchy(omarchy::tests::DARK, cx);
    cx.update(|cx| apply(&prefs(ThemePreference::System, ""), None, cx));
    cx.read(|cx| assert_eq!(cx.theme().theme_name().as_ref(), "Omarchy"));
}

#[gpui_kit::test]
fn the_accent_keeps_the_system_mode(cx: &mut TestAppContext) {
    setup(cx);
    let without = cx.update(|cx| {
        apply(&prefs(ThemePreference::System, ""), None, cx);
        cx.theme().mode
    });
    use_accent(0x3584e4, cx);
    cx.update(|cx| apply(&prefs(ThemePreference::System, ""), None, cx));
    cx.read(|cx| assert_eq!(cx.theme().mode, without));
}

#[gpui_kit::test]
fn an_accent_that_reads_stays_exactly_as_the_desktop_has_it(cx: &mut TestAppContext) {
    setup(cx);
    for accent in GNOME_ACCENTS {
        use_accent(accent, cx);
        cx.update(|cx| apply(&prefs(ThemePreference::Dark, ""), None, cx));
        let wanted = gpui_kit::rgb(accent).into();
        let surfaces = cx.read(|cx| {
            let t = cx.theme();
            [t.background, t.sidebar, t.secondary, t.popover]
        });
        if surfaces.iter().all(|s| contrast(wanted, *s) >= 3.1) {
            cx.read(|cx| assert_eq!(cx.theme().primary, wanted, "{accent:06x}"));
        }
    }
}

#[gpui_kit::test]
fn ui_colors_matches_theme_tokens_and_meets_wcag_contrast(cx: &mut TestAppContext) {
    setup(cx);
    for (mode, name) in [
        (ThemePreference::Dark, ""),
        (ThemePreference::Light, ""),
        (ThemePreference::Dark, "Catppuccin Mocha"),
        (ThemePreference::Light, "Catppuccin Latte"),
    ] {
        cx.update(|cx| apply(&prefs(mode, name), None, cx));
        cx.read(|cx| {
            let c = UiColors::of(cx);
            let t = cx.theme();
            assert_eq!(c.fg, t.foreground);
            assert_eq!(c.muted, t.muted_foreground);
            assert_eq!(c.bg, t.background);
            assert_eq!(c.secondary, t.secondary);
            assert_eq!(c.muted_bg, t.muted);
            assert_eq!(c.border, t.border);
            assert_eq!(c.hairline, crate::surface::hairline_color(cx));
            assert_eq!(c.primary, t.primary);
            assert_eq!(c.info, t.info);
            assert_eq!(c.success, t.success);
            assert_eq!(c.warning, t.warning);
            assert_eq!(c.danger, t.danger);

            for (label, ink) in [
                ("warn_fg", c.warn_fg),
                ("success_fg", c.success_fg),
                ("danger_fg", c.danger_fg),
            ] {
                for (surface_name, surface) in [("bg", c.bg), ("secondary", c.secondary)] {
                    let ratio = contrast(ink, surface);
                    assert!(
                        ratio >= TEXT_CONTRAST,
                        "{mode:?}/{name} {label} on {surface_name}: contrast {ratio:.2} < {TEXT_CONTRAST}"
                    );
                }
            }
        });
    }
}

#[gpui_kit::test]
fn apply_enforces_safe_mode_suppression_across_direct_calls_and_reapply(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().expect("tempdir");
    let _ = irori_core::Paths::init(irori_core::Paths::under(dir.path()));
    let backend =
        irori_services::Backend::start_for_tests(|_, _| vec![]).expect("isolated backend");
    backend.ext_host.set_suppressed(true);
    backend.settings.update_app(|s| {
        s.ui.theme = ThemePreference::Dark;
        s.ui.theme_name = "Catppuccin Mocha".into();
    });

    cx.update(|cx| {
        gpui_kit::init(cx);
        install(cx);
        crate::state::AppState::install(backend.clone(), cx);
        let mut custom = prefs(ThemePreference::Dark, "Catppuccin Mocha");
        custom.font_size = 16.0;
        apply(&custom, None, cx);
    });

    cx.read(|cx| {
        let applied = cx.global::<Applied>();
        assert_eq!(
            applied.dark.as_ref(),
            DEFAULT_DARK,
            "safe mode must suppress non-default theme_name even on direct irori_ui::theme::apply"
        );
        assert_eq!(
            applied.light.as_ref(),
            DEFAULT_LIGHT,
            "safe mode must keep builtin light theme"
        );
    });

    // Triggering `reapply(cx)` (as desktop/wallpaper watchers do) must also keep safe mode active.
    cx.update(reapply);
    cx.read(|cx| {
        let applied = cx.global::<Applied>();
        assert_eq!(applied.dark.as_ref(), DEFAULT_DARK);
        assert_eq!(applied.light.as_ref(), DEFAULT_LIGHT);
    });
}

mod desktop;

#[gpui_kit::test]
fn idle_switch_track_separates_thumb_from_settings_backgrounds(cx: &mut TestAppContext) {
    setup(cx);
    for (mode, name) in [
        (ThemePreference::Dark, "Irori Night"),
        (ThemePreference::Light, ""),
        (ThemePreference::Dark, "Catppuccin Mocha"),
        (ThemePreference::Light, "Catppuccin Latte"),
    ] {
        cx.update(|cx| apply(&prefs(mode, name), None, cx));
        cx.read(|cx| {
            let t = cx.theme();
            let track: Hsla = t.tokens.switch.into();
            let thumb: Hsla = t.tokens.switch_thumb.into();
            for surface in [t.background, t.secondary, t.popover, thumb] {
                let ratio = contrast(track, surface);
                assert!(
                    ratio >= ICON_CONTRAST,
                    "{mode:?}/{name} {surface:?}: {ratio:.2}"
                );
            }
        });
    }
}

#[gpui_kit::test]
fn unzoomed_size_retains_text_preferences_across_desktop_and_big_picture(cx: &mut TestAppContext) {
    setup(cx);
    cx.update(|cx| {
        let mut custom = prefs(ThemePreference::Dark, "");
        custom.font_size = 20.;
        apply(&custom, None, cx);
        set_text_scale(1.25, cx);
        assert_eq!(unzoomed_font_size(cx), Some(px(25.)));
        assert_eq!(cx.theme().font_size, px(25. * DESKTOP_INTERFACE_SCALE));
        set_zoom(Some(2.), cx);
        assert_eq!(unzoomed_font_size(cx), Some(px(25.)));
        assert_eq!(cx.theme().font_size, px(50.));
    });
}

fn surface_pack() -> crate::pack_theme::LoadedDesktopPack {
    let manifest = serde_json::json!({
        "manifest_version":2,"id":"example.scale","name":"Scale","version":"1.0.0",
        "targets":["desktop"],
        "desktop":{"geometry":{"typography_scale":1.25,"border_width":3.0},
                   "glass":{"opacity":0.6,"tint":"#448acb","blur_px":32.0}}
    });
    crate::pack_theme::LoadedDesktopPack {
        dir: Default::default(),
        discovered: Default::default(),
        is_dev: true,
        manifest: serde_json::from_value(manifest).unwrap(),
    }
}

#[gpui_kit::test]
fn pack_surface_scales_desktop_without_changing_tv_or_user_zoom(cx: &mut TestAppContext) {
    setup(cx);
    cx.update(|cx| {
        let mut ui = prefs(ThemePreference::Dark, "");
        let zoomed = |base: f32| px(base * DESKTOP_INTERFACE_SCALE);
        apply(&ui, None, cx);
        assert_eq!(cx.theme().font_size, zoomed(16.));
        crate::pack_theme::stage_active_pack(Some(surface_pack()), cx);
        apply(&ui, None, cx);
        assert_eq!(cx.theme().font_size, zoomed(20.));
        assert_eq!(crate::surface::panel_border(cx), px(3.));
        assert_eq!(crate::surface::panel_blur(cx), Some(32.));
        set_zoom(Some(1.), cx);
        assert_eq!(cx.theme().font_size, px(16.));
        assert_eq!(crate::surface::panel_border(cx), px(1.));
        set_zoom(None, cx);
        assert_eq!(cx.theme().font_size, zoomed(20.));
        set_text_scale(1.5, cx);
        assert_eq!(cx.theme().font_size, zoomed(30.));
        set_text_scale(1., cx);
        ui.font_size = 18.;
        ui.pack_layout.use_local("iroriUi.fontSize");
        apply(&ui, None, cx);
        assert_eq!(cx.theme().font_size, zoomed(18.));
        crate::pack_theme::stage_active_pack(None, cx);
        apply(&ui, None, cx);
        assert_eq!(cx.theme().font_size, zoomed(18.));
        assert_eq!(crate::surface::panel_blur(cx), None);
    });
}

#[gpui_kit::test]
fn pack_surface_preserves_contrast_and_reduced_transparency(cx: &mut TestAppContext) {
    use crate::surface::{panel_blur, panel_border, panel_fill};
    setup(cx);
    cx.update(|cx| {
        let mut ui = prefs(ThemePreference::Dark, "");
        crate::pack_theme::stage_active_pack(Some(surface_pack()), cx);
        for mode in [ThemePreference::Dark, ThemePreference::Light] {
            ui.theme = mode;
            apply(&ui, None, cx);
            let t = cx.theme();
            let color = panel_fill(t.popover, cx);
            assert!(color.a >= 0.6 && color.a <= 1.);
            for bg in [gpui_kit::black(), gpui_kit::white()] {
                assert!(crate::style::contrast(bg.blend(color), t.popover_foreground) >= 4.5);
            }
        }
        ui.translucency = irori_core::settings::Translucency::Off;
        apply(&ui, None, cx);
        assert_eq!(panel_fill(cx.theme().popover.opacity(0.6), cx).a, 1.);
        assert_eq!(panel_blur(cx), None);
        ui.translucency = irori_core::settings::Translucency::Auto;
        cx.set_global(SystemLook {
            more_contrast: true,
            revision: 10,
            ..Default::default()
        });
        apply(&ui, None, cx);
        assert_eq!(panel_fill(cx.theme().popover.opacity(0.6), cx).a, 1.);
        assert_eq!(panel_border(cx), px(1.));
        assert_eq!(cx.theme().font_size, px(16. * DESKTOP_INTERFACE_SCALE));
    });
}
