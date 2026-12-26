use super::*;

#[test]
fn preference_tabs_follow_registry_paths() {
    for (path, index) in [
        ("iroriUi.bigPictureHoldButton", 0),
        ("iroriBigPicture.customSoundPack", 0),
        ("iroriUi.bigPictureLayout", 1),
        ("panel.big-screen-navigation", 2),
        ("iroriOverlay.toggleTrigger", 3),
        ("panel.overlay", 3),
        ("iroriUi.wallpaperColorsFile", 0),
        ("iroriUi.translucency", 1),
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
    let removed = "pref-open-settings.field.panel_removed_games.label";
    assert!(vcx.debug_bounds(removed).is_none());
    assert!(vcx.debug_bounds("row-addDesktopShortcuts").is_none());
    let folders = vcx.debug_bounds("pref-settings.group.folders").unwrap();
    let nav = vcx.debug_bounds("pref-settings.group.library").unwrap();
    assert!(folders.right() <= nav.left());
    click(&mut vcx, "pref-open-settings.group.new_installs");
    assert!(vcx.debug_bounds("row-addDesktopShortcuts").is_some());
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
            .is_some()
    );
    assert!(vcx.debug_bounds("row-iroriUi.bigPictureScale").is_some());
    assert!(vcx.debug_bounds("row-iroriUi.bigPictureLayout").is_none());
    click(&mut vcx, "big-screen-look");
    assert!(vcx.debug_bounds("row-iroriUi.bigPictureLayout").is_some());
    assert!(
        vcx.debug_bounds("row-iroriBigPicture.customSoundPack")
            .is_none()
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
            "row-startInConsoleMode",
            "row-iroriBigPicture.sounds",
        ),
        ("appearance", "row-iroriUi.theme", "row-iroriUi.accentColor"),
    ] {
        vcx.update(|w, cx| view.update(cx, |v, cx| v.set_section(route, w, cx)));
        redraw(&mut vcx);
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
                    _ => prefs.font_size,
                }
            });
            assert_eq!(actual, wanted, "{path} {key}, row {row:?}");
        }
    }
}
