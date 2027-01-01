use super::*;

#[test]
fn preference_tabs_follow_registry_paths() {
    for (path, index) in [
        ("iroriUi.bigPictureHoldButton", 0),
        ("iroriBigPicture.customSoundPack", 1),
        ("iroriUi.bigPictureLayout", 1),
        ("panel.big-screen-navigation", 2),
        ("iroriOverlay.toggleTrigger", 3),
        ("panel.overlay", 3),
        ("iroriUi.wallpaperColorsFile", 0),
        ("iroriUi.translucency", 1),
        ("iroriUi.libraryBackgroundBlur", 1),
        ("iroriUi.heroBannerStrength", 3),
        ("iroriUi.showHeroLogos", 3),
        ("iroriUi.libraryAutoLayout", 2),
    ] {
        assert_eq!(
            tab(area(crate::registry::find(path).unwrap())),
            index,
            "{path}"
        );
    }
}

use crate::{ui_tests::open, view::SettingsView};
use gpui_kit::{TestAppContext, VisualTestContext, px, size};

fn redraw(vcx: &mut VisualTestContext) {
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
    vcx.run_until_parked();
}

#[track_caller]
fn click(vcx: &mut VisualTestContext, selector: &'static str) {
    let bounds = vcx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("Missing {selector}"));
    vcx.simulate_click(bounds.center(), Default::default());
    redraw(vcx);
}

#[gpui_kit::test]
fn startup_and_tray_reflow_without_losing_their_controls(cx: &mut TestAppContext) {
    let (handle, _) = open(cx, |w, cx| SettingsView::new("general/app".into(), w, cx));
    let mut vcx = VisualTestContext::from_window(handle, cx);
    for width in [1440., 960., 1920.] {
        vcx.simulate_resize(size(px(width), px(1000.)));
        redraw(&mut vcx);
        let summary = vcx.debug_bounds("startup-summary").unwrap();
        let banner = vcx.debug_bounds("startup-banner").unwrap();
        assert!(summary.size.width >= px(190.) && summary.right() <= banner.right());
        assert!(banner.size.height < px(270.) && summary.bottom() <= banner.bottom());
        let app = vcx
            .debug_bounds("pref-settings.group.tray_and_window")
            .unwrap();
        let tray = vcx.debug_bounds("pref-settings.pref.tray").unwrap();
        let icon = vcx.debug_bounds("row-noTrayIcon").unwrap();
        let language = vcx.debug_bounds("row-uiLanguage").unwrap();
        assert!(app.contains(&language.origin) && language.right() <= app.right());
        assert!(tray.contains(&icon.origin) && icon.right() <= tray.right());
        assert!(tray.right() <= px(width));
        if width > 1000. {
            assert!(app.right() <= tray.left());
            assert_eq!(app.top(), tray.top());
        } else {
            assert!(app.bottom() <= tray.top());
        }
        assert!(vcx.debug_bounds("pref-open-big-screen").is_some());
    }
}

#[gpui_kit::test]
fn library_exposes_real_removed_entries_and_disclosures(cx: &mut TestAppContext) {
    let (handle, view) = open(cx, |w, cx| {
        SettingsView::new("general/library".into(), w, cx)
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.simulate_resize(size(px(1440.), px(1800.)));
    redraw(&mut vcx);
    assert!(vcx.debug_bounds("row-maxRecentGames").is_none());
    assert!(vcx.debug_bounds("row-iroriUi.sidebarRecentGames").is_none());
    assert!(vcx.debug_bounds("row-iroriUi.sidebarGameArt").is_none());
    let removed = "pref-open-settings.field.panel_removed_games.label";
    assert!(vcx.debug_bounds(removed).is_none());
    assert!(vcx.debug_bounds("row-addDesktopShortcuts").is_none());
    let folders = vcx.debug_bounds("pref-settings.group.folders").unwrap();
    let nav = vcx.debug_bounds("pref-settings.group.library").unwrap();
    assert!(folders.right() <= nav.left());
    click(&mut vcx, "pref-open-settings.group.new_installs");
    assert!(vcx.debug_bounds("row-addDesktopShortcuts").is_some());
    let group = vcx.debug_bounds("compact-addDesktopShortcuts").unwrap();
    for id in [
        "row-addDesktopShortcuts",
        "row-addStartMenuShortcuts",
        "row-addSteamShortcuts",
    ] {
        let member = vcx.debug_bounds(id).unwrap();
        assert!(group.contains(&member.center()), "{id}");
    }
    vcx.update(|_, cx| {
        models(cx).library.clone().update(cx, |lib, cx| {
            std::sync::Arc::make_mut(&mut lib.user).removed.insert(
                "steam:104".into(),
                irori_services::RemovedGame {
                    title: "Test".into(),
                    removed_at: "2026-01-01T15:00:00Z".into(),
                },
            );
            cx.notify();
        });
    });
    redraw(&mut vcx);
    click(&mut vcx, removed);
    assert!(vcx.debug_bounds("row-panel.removedGames").is_some());
    click(&mut vcx, removed);
    assert!(vcx.debug_bounds("row-panel.removedGames").is_none());
    vcx.update(|w, cx| view.update(cx, |v, cx| v.set_section("field:panel.removedGames", w, cx)));
    redraw(&mut vcx);
    assert!(vcx.debug_bounds("row-panel.removedGames").is_some());
    vcx.update(|_, cx| {
        models(cx).library.clone().update(cx, |lib, cx| {
            std::sync::Arc::make_mut(&mut lib.user).removed.clear();
            cx.notify();
        });
    });
    redraw(&mut vcx);
    assert!(vcx.debug_bounds(removed).is_none());
}

#[gpui_kit::test]
fn screen_tabs_separate_navigation_and_overlay_and_reveal_search_results(cx: &mut TestAppContext) {
    let (handle, view) = open(cx, |w, cx| {
        SettingsView::new("general/big-picture".into(), w, cx)
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.simulate_resize(size(px(1440.), px(900.)));
    redraw(&mut vcx);
    assert!(
        vcx.debug_bounds("row-iroriBigPicture.customSoundPack")
            .is_none()
    );
    assert!(vcx.debug_bounds("row-iroriUi.bigPictureScale").is_none());
    assert!(vcx.debug_bounds("row-iroriUi.bigPictureLayout").is_none());
    click(&mut vcx, "big-screen-look");
    assert!(vcx.debug_bounds("row-iroriUi.bigPictureScale").is_some());
    assert!(vcx.debug_bounds("row-iroriUi.bigPictureLayout").is_some());
    assert!(
        vcx.debug_bounds("row-iroriBigPicture.customSoundPack")
            .is_some()
    );
    click(&mut vcx, "big-screen-nav");
    assert!(
        vcx.debug_bounds("row-panel.big-screen-navigation")
            .is_some()
    );
    assert!(vcx.debug_bounds("row-panel.overlay").is_none());
    click(&mut vcx, "big-screen-game");
    assert!(vcx.debug_bounds("row-panel.overlay").is_some());
    assert!(
        vcx.debug_bounds("row-panel.big-screen-navigation")
            .is_none()
    );
    vcx.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.set_section("field:iroriUi.bigPictureTheme", w, cx)
        })
    });
    redraw(&mut vcx);
    assert!(vcx.debug_bounds("row-iroriUi.bigPictureTheme").is_some());
    assert!(vcx.debug_bounds("row-panel.overlay").is_none());
}

#[gpui_kit::test]
fn appearance_preview_precedes_separate_editors_and_adapts_to_small_windows(
    cx: &mut TestAppContext,
) {
    let (handle, view) = open(cx, |w, cx| SettingsView::new("appearance".into(), w, cx));
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.simulate_resize(size(px(1440.), px(900.)));
    redraw(&mut vcx);
    let preview = vcx.debug_bounds("appearance-banner").unwrap();
    let palettes = vcx.debug_bounds("pref-settings.group.theme").unwrap();
    let accent = vcx
        .debug_bounds("pref-settings.field.ui_accent_color.label")
        .unwrap();
    assert!(preview.bottom() <= palettes.top());
    assert!(palettes.right() <= accent.left());
    click(&mut vcx, "look-tab-3");
    assert!(vcx.debug_bounds("pref-game-pages").is_some());
    assert!(vcx.debug_bounds("row-iroriUi.theme").is_none());
    let form = vcx.read(|cx| view.read(cx).app_form().clone());
    vcx.update(|_, cx| form.update(cx, |f, cx| f.step_preference_tab(true, 1, cx)));
    redraw(&mut vcx);
    assert!(vcx.debug_bounds("row-iroriUi.theme").is_some());
    vcx.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.set_section("field:iroriUi.translucency", w, cx)
        })
    });
    redraw(&mut vcx);
    assert!(vcx.debug_bounds("row-iroriUi.translucency").is_some());
    assert!(vcx.debug_bounds("row-iroriUi.libraryBackground").is_some());
    vcx.simulate_resize(size(px(960.), px(600.)));
    redraw(&mut vcx);
    assert!(vcx.debug_bounds("appearance-preview-toggle").is_some());
    let background = vcx.debug_bounds("pref-settings.group.background").unwrap();
    let glass = vcx
        .debug_bounds("pref-settings.field.ui_translucency.label")
        .unwrap();
    assert!(glass.top() >= background.bottom() && glass.right() <= px(960.));
}

#[gpui_kit::test]
fn rating_system_follows_the_age_rating_switch(cx: &mut TestAppContext) {
    let (handle, view) = open(cx, |w, cx| {
        SettingsView::new("general/library".into(), w, cx)
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.simulate_resize(size(px(1440.), px(1200.)));
    redraw(&mut vcx);
    let form = vcx.read(|cx| view.read(cx).app_form().clone());
    for show in [false, true] {
        vcx.update(|w, cx| {
            form.update(cx, |f, cx| {
                f.write_for_test("iroriUi.showAgeRatings", show.into(), w, cx);
            })
        });
        redraw(&mut vcx);
        assert_eq!(
            vcx.debug_bounds("compact-iroriUi.showAgeRatings").is_some(),
            show
        );
        assert_eq!(
            vcx.debug_bounds("row-iroriUi.ageRatingBoard").is_some(),
            show
        );
    }
}

#[gpui_kit::test]
fn sidebar_search_reveals_both_controls_in_appearance(cx: &mut TestAppContext) {
    let (handle, view) = open(cx, |w, cx| {
        SettingsView::new("general/library".into(), w, cx)
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    for (width, path) in [
        (1440., "field:iroriUi.sidebarGameArt"),
        (960., "field:iroriUi.sidebarRecentGames"),
    ] {
        vcx.simulate_resize(size(px(width), px(900.)));
        vcx.update(|w, cx| view.update(cx, |v, cx| v.set_section(path, w, cx)));
        redraw(&mut vcx);
        let group = vcx.debug_bounds("pref-settings.group.sidebar").unwrap();
        let art = vcx.debug_bounds("row-iroriUi.sidebarGameArt").unwrap();
        let recent = vcx.debug_bounds("row-iroriUi.sidebarRecentGames").unwrap();
        assert!(group.contains(&art.origin) && group.contains(&recent.origin));
        assert!(art.bottom() <= recent.top() && group.right() <= px(width));
        assert!(vcx.debug_bounds("row-maxRecentGames").is_some());
    }
}

#[gpui_kit::test]
fn recomp_catalog_keeps_previous_url_until_a_valid_edit(cx: &mut TestAppContext) {
    const PATH: &str = "iroriRecompsCatalogUrl";
    let (handle, view) = open(cx, |w, cx| {
        SettingsView::new("general/library".into(), w, cx)
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.update(|w, cx| {
        view.read(cx).app_form().clone().update(cx, |form, cx| {
            form.write_for_test("iroriRecomps", serde_json::json!(true), w, cx);
            let mut edit = |text: &str, valid: bool, saved: &str| {
                form.texts
                    .get(PATH)
                    .unwrap()
                    .update(cx, |state, cx| state.set_value(text.to_owned(), w, cx));
                form.commit_text(PATH, w, cx);
                assert_eq!(form.errors.contains_key(PATH), !valid, "{text}");
                assert_eq!(
                    irori_ui::backend(cx).settings.app().recomps_catalog_url,
                    saved
                );
            };
            let url = "https://example.invalid/catalog.json";
            edit(url, true, url);
            for invalid in [
                "abc",
                "https://",
                "invalid://example.invalid",
                "http://bad host/",
                "https://example.invalid/bad path",
                "http:catalog",
            ] {
                edit(invalid, false, url);
            }
            edit(
                "http://localhost:8080/pc.json",
                true,
                "http://localhost:8080/pc.json",
            );
            edit(" ", true, "");
        });
    });
}

#[gpui_kit::test]
fn preferences_use_both_columns_for_related_controls(cx: &mut TestAppContext) {
    let (handle, view) = open(cx, |w, cx| SettingsView::new("general/app".into(), w, cx));
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.simulate_resize(size(px(1440.), px(1500.)));
    let mut missing = Vec::new();
    for (route, first, second) in [
        ("general/app", "row-uiLanguage", "row-noTrayIcon"),
        (
            "general/library",
            "row-panel.libraryFolders",
            "row-iroriUi.viewerMode",
        ),
        (
            "general/big-picture",
            "row-iroriUi.bigPictureLayout",
            "row-iroriBigPicture.sounds",
        ),
        ("appearance", "row-iroriUi.theme", "row-iroriUi.accentColor"),
    ] {
        vcx.update(|w, cx| view.update(cx, |v, cx| v.set_section(route, w, cx)));
        redraw(&mut vcx);
        if route == "general/big-picture" {
            click(&mut vcx, "big-screen-look");
        }
        let positioned = vcx
            .debug_bounds(first)
            .zip(vcx.debug_bounds(second))
            .is_some_and(|(left, right)| {
                left.right() <= right.left() && right.right() <= px(1440.)
            });
        if !positioned {
            missing.push(route);
        }
    }
    assert!(
        missing.is_empty(),
        "missing side-by-side controls in {missing:?}"
    );
}

#[gpui_kit::test]
fn undo_returns_keyboard_focus_to_the_restored_switch(cx: &mut TestAppContext) {
    let (handle, _) = open(cx, |w, cx| SettingsView::new("general/app".into(), w, cx));
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.simulate_resize(size(px(1280.), px(1540.)));
    redraw(&mut vcx);
    let highlight = vcx.debug_bounds("settings-highlight-changed").unwrap();
    vcx.simulate_click(highlight.center(), Default::default());
    redraw(&mut vcx);
    let values = |vcx: &mut VisualTestContext| {
        vcx.update(|_, cx| {
            let app = irori_ui::backend(cx).settings.app();
            (app.ui.start_maximized, app.hide_window_on_protocol_launch)
        })
    };
    for selector in [
        "row-iroriUi.startMaximized",
        "row-hideWindowOnProtocolLaunch",
    ] {
        let row = vcx.debug_bounds(selector).unwrap();
        vcx.simulate_click(
            gpui_kit::point(row.right() - px(34.), row.center().y),
            Default::default(),
        );
        redraw(&mut vcx);
    }
    assert_eq!(values(&mut vcx), (true, true));
    let reset = vcx.debug_bounds("reset-iroriUi.startMaximized").unwrap();
    vcx.simulate_click(reset.center(), Default::default());
    redraw(&mut vcx);
    assert_eq!(values(&mut vcx), (false, true));
    let keystroke = gpui_kit::Keystroke::parse("space").unwrap();
    vcx.simulate_event(gpui_kit::KeyDownEvent {
        keystroke: keystroke.clone(),
        is_held: false,
        prefer_character_input: false,
    });
    vcx.simulate_event(gpui_kit::KeyUpEvent { keystroke });
    redraw(&mut vcx);
    assert_eq!(
        values(&mut vcx),
        (true, true),
        "Space must toggle the restored switch"
    );
}

#[gpui_kit::test]
fn appearance_sliders_accept_home_end_after_pointer_focus(cx: &mut TestAppContext) {
    let (h, view) = open(cx, |w, cx| SettingsView::new("appearance".into(), w, cx));
    let mut vcx = VisualTestContext::from_window(h, cx);
    vcx.simulate_resize(size(px(1440.), px(1900.)));
    redraw(&mut vcx);
    for (path, selector, min, max) in [
        (
            "iroriUi.libraryBackgroundStrength",
            "slider-iroriUi.libraryBackgroundStrength",
            0.,
            100.,
        ),
        (
            "iroriUi.libraryBackgroundDim",
            "slider-iroriUi.libraryBackgroundDim",
            0.,
            100.,
        ),
        (
            "iroriUi.heroBannerStrength",
            "slider-iroriUi.heroBannerStrength",
            0.,
            100.,
        ),
        ("iroriUi.fontSize", "slider-iroriUi.fontSize", 12., 24.),
    ] {
        vcx.update(|w, cx| {
            view.update(cx, |view, cx| {
                view.set_section(&format!("field:{path}"), w, cx)
            })
        });
        redraw(&mut vcx);
        let row = vcx
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("Missing {selector}"));
        let track = row.center();
        vcx.simulate_click(track, Default::default());
        redraw(&mut vcx);
        for (key, wanted) in [("end", max), ("home", min)] {
            vcx.simulate_keystrokes(key);
            vcx.run_until_parked();
            vcx.executor()
                .advance_clock(std::time::Duration::from_millis(550));
            redraw(&mut vcx);
            let actual = vcx.read(|cx| {
                let prefs = &irori_ui::backend(cx).settings.app().ui;
                match path {
                    "iroriUi.libraryBackgroundStrength" => prefs.library_background_strength as f32,
                    "iroriUi.libraryBackgroundDim" => prefs.library_background_dim as f32,
                    "iroriUi.heroBannerStrength" => prefs.hero_banner_strength as f32,
                    _ => prefs.font_size,
                }
            });
            assert_eq!(actual, wanted, "{path} {key}, row {row:?}");
        }
    }
}

#[gpui_kit::test]
fn appearance_hero_search_controls_are_independent_of_library_background(cx: &mut TestAppContext) {
    use irori_settings_schema::{LibraryBackground, LibraryBackgroundBlur};
    let (h, view) = open(cx, |w, cx| {
        irori_ui::backend(cx).settings.update_app(|s| {
            s.ui.library_background = LibraryBackground::None;
            s.ui.hero_banner_strength = 15;
            s.ui.show_hero_logos = true;
        });
        SettingsView::new("field:iroriUi.heroBannerStrength".into(), w, cx)
    });
    let mut vcx = VisualTestContext::from_window(h, cx);
    vcx.simulate_resize(size(px(960.), px(1000.)));
    redraw(&mut vcx);
    let prefs =
        |vcx: &VisualTestContext| vcx.read(|cx| irori_ui::backend(cx).settings.app().ui.clone());
    let slider = vcx
        .debug_bounds("slider-iroriUi.heroBannerStrength")
        .unwrap();
    let logos = vcx.debug_bounds("row-iroriUi.showHeroLogos").unwrap();
    let games = vcx.debug_bounds("pref-game-pages").unwrap();
    assert!(slider.bottom() <= logos.top() && logos.bottom() <= games.top());
    assert!(logos.right() <= px(960.) && slider.left() >= px(0.));
    click(&mut vcx, "default-iroriUi.heroBannerStrength");
    vcx.executor()
        .advance_clock(std::time::Duration::from_millis(550));
    redraw(&mut vcx);
    assert_eq!(prefs(&vcx).hero_banner_strength, 70);
    let logos = vcx.debug_bounds("row-iroriUi.showHeroLogos").unwrap();
    vcx.simulate_click(
        gpui_kit::point(logos.right() - px(34.), logos.center().y),
        Default::default(),
    );
    redraw(&mut vcx);
    assert!(!prefs(&vcx).show_hero_logos, "toggle {logos:?}");
    click(&mut vcx, "look-tab-1");
    assert!(
        vcx.debug_bounds("row-iroriUi.libraryBackgroundBlur")
            .is_none()
    );
    click(&mut vcx, "seg-iroriUi.libraryBackground-s:game_art");
    click(&mut vcx, "look-tab-3");
    vcx.simulate_resize(size(px(1440.), px(1400.)));
    vcx.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.set_section("field:iroriUi.libraryBackgroundBlur", w, cx)
        })
    });
    redraw(&mut vcx);
    for (selector, expected) in [
        (
            "seg-iroriUi.libraryBackgroundBlur-s:soft",
            LibraryBackgroundBlur::Soft,
        ),
        (
            "seg-iroriUi.libraryBackgroundBlur-s:standard",
            LibraryBackgroundBlur::Standard,
        ),
        (
            "seg-iroriUi.libraryBackgroundBlur-s:sharp",
            LibraryBackgroundBlur::Sharp,
        ),
    ] {
        click(&mut vcx, selector);
        assert_eq!(prefs(&vcx).library_background_blur, expected);
    }
    vcx.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.set_section("field:iroriUi.showHeroLogos", w, cx)
        })
    });
    redraw(&mut vcx);
    assert!(vcx.debug_bounds("row-iroriUi.showHeroLogos").is_some());
    assert!(!prefs(&vcx).show_hero_logos);
    assert_eq!(prefs(&vcx).hero_banner_strength, 70);
}

#[gpui_kit::test]
fn big_screen_backdrop_fields_open_via_search_and_reset_explicit_full_opacity(
    cx: &mut TestAppContext,
) {
    let (handle, _) = open(cx, |w, cx| {
        SettingsView::new("field:iroriBigPicture.backdropOpacity".into(), w, cx)
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.simulate_resize(size(px(960.), px(1120.)));
    redraw(&mut vcx);
    let prefs = |vcx: &VisualTestContext| {
        vcx.read(|cx| irori_ui::backend(cx).settings.app().big_picture.clone())
    };
    let opacity = "iroriBigPicture.backdropOpacity";
    assert_eq!(prefs(&vcx).backdrop_opacity, None);
    vcx.read(|cx| {
        assert_eq!(
            crate::search_catalog::current_value_preview(opacity, cx),
            Some(t("settings.option.bp_backdrop_opacity.auto"))
        );
    });
    let blur = vcx
        .debug_bounds("row-iroriBigPicture.backdropBlur")
        .unwrap();
    let slider = vcx
        .debug_bounds("slider-iroriBigPicture.backdropOpacity")
        .unwrap();
    assert!(blur.right() <= px(960.) && slider.right() <= px(960.));
    click(&mut vcx, "seg-iroriBigPicture.backdropBlur-s:soft");
    assert_eq!(prefs(&vcx).backdrop_blur.as_deref(), Some("soft"));
    click(&mut vcx, "slider-iroriBigPicture.backdropOpacity");
    for (key, value) in [("home", 0), ("end", 100)] {
        vcx.simulate_keystrokes(key);
        vcx.run_until_parked();
        vcx.executor()
            .advance_clock(std::time::Duration::from_millis(550));
        redraw(&mut vcx);
        assert_eq!(prefs(&vcx).backdrop_opacity, Some(value));
    }
    click(&mut vcx, "default-iroriBigPicture.backdropOpacity");
    assert_eq!(prefs(&vcx).backdrop_opacity, None);
    assert_eq!(prefs(&vcx).backdrop_blur.as_deref(), Some("soft"));
    click(&mut vcx, "seg-iroriBigPicture.backdropBlur-null");
    assert_eq!(prefs(&vcx).backdrop_blur, None);
    click(&mut vcx, "slider-iroriBigPicture.backdropOpacity");
    vcx.simulate_keystrokes("left");
    redraw(&mut vcx);
    click(&mut vcx, "default-iroriBigPicture.backdropOpacity");
    vcx.executor()
        .advance_clock(std::time::Duration::from_millis(550));
    redraw(&mut vcx);
    assert_eq!(
        prefs(&vcx).backdrop_opacity,
        None,
        "Pending writes must be dropped"
    );
}

#[gpui_kit::test]
fn appearance_game_page_tab_renders_1068_controls_and_theme_tab_does_not(cx: &mut TestAppContext) {
    let _guard = crate::lock_test_settings();
    let (handle, _) = open(cx, |w, cx| SettingsView::new("appearance".into(), w, cx));
    let mut vcx = VisualTestContext::from_window(handle, cx);
    redraw(&mut vcx);

    let controls_1068 = [
        "row-iroriUi.aboutSectionSize",
        "row-iroriUi.showGamePageCompatBadges",
        "panel-default-detail-rows",
    ];
    for sel in controls_1068 {
        assert!(
            vcx.debug_bounds(sel).is_none(),
            "{sel} must not leak into Appearance -> Theme tab (look_tab == 0)"
        );
    }

    click(&mut vcx, "look-tab-3");
    for sel in [
        "row-iroriUi.heroBannerStrength",
        "row-iroriUi.showHeroLogos",
        "row-iroriUi.aboutSectionSize",
        "row-iroriUi.showGamePageCompatBadges",
        "panel-default-detail-rows",
    ] {
        assert!(
            vcx.debug_bounds(sel).is_some(),
            "{sel} must render in Appearance -> Game page tab (look_tab == 3)"
        );
    }
}

#[gpui_kit::test]
fn grouped_navigation_keeps_old_links_and_switches_both_ways(cx: &mut TestAppContext) {
    let (handle, view) = open(cx, |w, cx| {
        SettingsView::new("general/library".into(), w, cx)
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.simulate_resize(size(px(1280.), px(800.)));
    redraw(&mut vcx);
    click(&mut vcx, "media-display");
    assert!(vcx.debug_bounds("library-behavior").is_some());
    click(&mut vcx, "library-behavior");
    assert!(vcx.debug_bounds("row-panel.libraryFolders").is_some());
    for (route, selector) in [
        ("advanced/artwork", "media-sources"),
        ("about", "system-recovery"),
        ("logs", "system-about"),
        ("system/recovery", "row-action.reset-settings"),
        ("general", "startup-banner"),
        ("field:panel.libraryFolders", "library-folder-open-0"),
        ("controller/overlay", "big-screen-game"),
    ] {
        vcx.update(|w, cx| view.update(cx, |v, cx| v.set_section(route, w, cx)));
        redraw(&mut vcx);
        assert!(
            vcx.debug_bounds(selector).is_some(),
            "{route} should show {selector}"
        );
    }
}

#[gpui_kit::test]
fn only_changes_excludes_unmodified_controls_and_can_be_cleared(cx: &mut TestAppContext) {
    let _guard = crate::lock_test_settings();
    let (handle, view) = open(cx, |w, cx| {
        irori_ui::backend(cx).settings.update_app(|app| {
            app.ui.highlight_changed_settings = false;
            app.exit_to_tray = true;
        });
        SettingsView::new("general/app".into(), w, cx)
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.simulate_resize(size(px(1280.), px(800.)));
    redraw(&mut vcx);
    click(&mut vcx, "settings-only-changed");
    vcx.read(|cx| {
        assert!(view.read(cx).query().is_empty());
        let paths = view.read(cx).app_form().read(cx).visible_paths();
        assert!(paths.contains(&"exitToTray"));
        assert!(!paths.contains(&"uiLanguage"));
    });
    vcx.update(|w, cx| view.update(cx, |v, cx| v.set_query("tray".into(), w, cx)));
    redraw(&mut vcx);
    vcx.read(|cx| {
        assert!(
            view.read(cx)
                .app_form()
                .read(cx)
                .visible_paths()
                .contains(&"exitToTray")
        )
    });
    vcx.update(|w, cx| view.update(cx, |v, cx| v.set_section("field:exitToTray", w, cx)));
    redraw(&mut vcx);
    click(&mut vcx, "settings-return-search");
    vcx.read(|cx| {
        assert_eq!(view.read(cx).query(), "tray");
        assert!(
            !view
                .read(cx)
                .app_form()
                .read(cx)
                .visible_paths()
                .contains(&"uiLanguage")
        );
    });
    click(&mut vcx, "settings-only-changed");
    vcx.read(|cx| assert_eq!(view.read(cx).query(), "tray"));
    vcx.update(|w, cx| view.update(cx, |v, cx| v.set_query(String::new(), w, cx)));
    redraw(&mut vcx);
    assert!(vcx.debug_bounds("startup-banner").is_some());
}

#[gpui_kit::test]
fn compact_preferences_follow_conditional_fields(cx: &mut TestAppContext) {
    let (handle, view) = open(cx, |w, cx| SettingsView::new("general/app".into(), w, cx));
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.simulate_resize(size(px(1440.), px(1800.)));
    let form = vcx.read(|cx| view.read(cx).app_form().clone());
    for (route, field, row, group, dependent, on, off) in [
        (
            "general/app",
            "iroriAchievementNotices",
            "row-iroriAchievementNotices",
            "compact-iroriAchievementNotices",
            "row-iroriAchievementToast.overGame",
            serde_json::json!(true),
            serde_json::json!(false),
        ),
        (
            "field:iroriUi.libraryBackground",
            "iroriUi.libraryBackground",
            "row-iroriUi.libraryBackground",
            "compact-iroriUi.libraryBackground",
            "row-iroriUi.libraryBackgroundPicture",
            serde_json::json!("picture"),
            serde_json::json!("none"),
        ),
        (
            "general/app",
            "iroriUi.quickLaunchShortcut",
            "row-iroriUi.quickLaunchShortcut",
            "compact-iroriUi.quickLaunchShortcut",
            "row-panel.quick_launch",
            serde_json::json!(true),
            serde_json::json!(false),
        ),
        (
            "general/big-picture",
            "iroriBigPicture.idleMinutes",
            "row-iroriBigPicture.idleMinutes",
            "compact-iroriBigPicture.idleMinutes",
            "row-iroriBigPicture.idleScreen",
            serde_json::json!(5),
            serde_json::json!(0),
        ),
    ] {
        vcx.update(|w, cx| view.update(cx, |v, cx| v.set_section(route, w, cx)));
        for (value, visible) in [(on, true), (off, false)] {
            vcx.update(|w, cx| form.update(cx, |f, cx| f.write_for_test(field, value, w, cx)));
            redraw(&mut vcx);
            assert!(vcx.debug_bounds(row).is_some());
            assert_eq!(
                vcx.debug_bounds(dependent).is_some(),
                visible,
                "{dependent}"
            );
            assert_eq!(vcx.debug_bounds(group).is_some(), visible, "{field}");
        }
    }
    assert!(vcx.debug_bounds("compact-startInConsoleMode").is_some());
    click(&mut vcx, "big-screen-look");
    assert!(vcx.debug_bounds("compact-iroriBigPicture.sounds").is_some());
}

#[gpui_kit::test]
fn relocated_fields_open_their_own_controls(cx: &mut TestAppContext) {
    let (h, view) = open(cx, |w, cx| SettingsView::new("general/app".into(), w, cx));
    let mut vcx = VisualTestContext::from_window(h, cx);
    vcx.simulate_resize(size(px(1440.), px(1900.)));
    for id in [
        "row-iroriInstallPerStore",
        "row-iroriUi.middleClickScroll",
        "row-iroriUi.bigPictureScale",
        "row-iroriUi.bigPictureFullscreen",
        "row-iroriNetworkMode",
        "row-iroriUi.trailerAutoplay",
        "row-maxRecentGames",
        "row-iroriRecompsCatalogUrl",
        "row-iroriPhysicalMediaLogos",
        "row-iroriUi.programIconArt",
        "row-allowInstallationBrokenAnticheat",
    ] {
        let path = id.strip_prefix("row-").unwrap();
        if !crate::registry::find(path).unwrap().supported_on_host() {
            continue;
        }
        vcx.update(|w, cx| view.update(cx, |v, cx| v.set_section(&format!("field:{path}"), w, cx)));
        redraw(&mut vcx);

        assert!(vcx.debug_bounds(id).is_some(), "{path}");
    }
}
