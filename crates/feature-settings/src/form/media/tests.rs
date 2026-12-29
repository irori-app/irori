use super::*;

#[test]
fn moves_are_bounded_and_reversible() {
    let original = METADATA_SOURCES.to_vec();
    assert!(moved_order(original.clone(), "Store", 0).is_none());
    assert!(moved_order(original.clone(), "SteamGridDB", original.len()).is_none());
    assert!(moved_order(original.clone(), "unknown", 3).is_none());
    let changed = moved_order(original.clone(), "Steam", 0).expect("Steam moves up");
    assert_eq!(changed.first(), Some(&"Steam"));
    assert_eq!(moved_order(changed, "Steam", 2), Some(original));
}

#[test]
fn preview_shows_four_available_sources_and_the_rest_as_a_count() {
    assert_eq!(
        summary(&["Steam", "IGDB", "Lutris", "VNDB", "GameDB", "LaunchBox"]).as_ref(),
        "Steam › IGDB › Lutris › VNDB +2"
    );
    assert_eq!(summary(&["Steam", "IGDB"]).as_ref(), "Steam › IGDB");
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

fn click(vcx: &mut VisualTestContext, selector: &'static str) {
    let bounds = vcx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("No {selector}"));
    vcx.simulate_click(bounds.center(), Default::default());
    redraw(vcx);
}

#[track_caller]
fn wait_for_offer(vcx: &mut VisualTestContext) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        redraw(vcx);
        if vcx.debug_bounds("media-dismiss-order").is_some() {
            return;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the save did not offer an optional refresh"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

#[gpui_kit::test]
fn media_priority_saves_before_refresh_and_resets_with_keyboard(cx: &mut TestAppContext) {
    let (handle, view) = open(cx, |w, cx| SettingsView::new("media".into(), w, cx));
    let mut vcx = VisualTestContext::from_window(handle, cx);
    let b = vcx.read(backend);
    b.settings.update_app(|s| s.metadata_order.clear());
    let initial = b.artwork_fill_state();
    vcx.simulate_resize(size(px(1600.), px(2000.)));
    redraw(&mut vcx);
    assert!(vcx.debug_bounds("media-source-Steam").is_none());
    click(&mut vcx, "media-sources");
    for source in [
        "media-source-Store",
        "media-source-Wikidata",
        "row-iroriWikidata",
        "media-source-Steam",
        "media-source-IGDB",
        "media-source-GameDB",
        "media-source-LaunchBox",
        "media-source-Lutris",
        "media-source-VNDB",
        "media-source-ScreenScraper",
        "media-source-Wikipedia",
        "media-source-SteamGridDB",
    ] {
        assert!(
            vcx.debug_bounds(source).is_some(),
            "{source} missing from order"
        );
    }
    assert!(vcx.debug_bounds("media-up-Wikidata").is_none());
    assert!(vcx.debug_bounds("media-down-Wikidata").is_none());
    let grip = vcx.debug_bounds("media-grip-Wikidata").unwrap().center();
    let target = vcx.debug_bounds("media-source-Store").unwrap().center();
    let left = gpui_kit::MouseButton::Left;
    let modifiers = gpui_kit::Modifiers::none();
    vcx.simulate_mouse_down(grip, left, modifiers);
    vcx.simulate_mouse_move(grip + gpui_kit::point(px(10.), px(0.)), left, modifiers);
    redraw(&mut vcx);
    vcx.simulate_mouse_move(target, left, modifiers);
    redraw(&mut vcx);
    vcx.simulate_mouse_up(target, left, modifiers);
    wait_for_offer(&mut vcx);
    assert_eq!(
        b.settings.app().ordered_sources().first(),
        Some(&"Wikidata")
    );
    assert!(
        vcx.debug_bounds("media-source-Wikidata").unwrap().top()
            < vcx.debug_bounds("media-source-Store").unwrap().top()
    );
    assert_eq!(b.artwork_fill_state(), initial);
    click(&mut vcx, "media-dismiss-order");
    assert!(vcx.debug_bounds("media-order-offer").is_none());
    assert_eq!(b.artwork_fill_state(), initial);
    let saved = || {
        irori_core::json_store::read::<irori_core::settings::AppSettings>(
            &irori_core::Paths::get().settings_file(),
        )
        .unwrap()
        .unwrap()
    };
    assert_eq!(saved().ordered_sources().first(), Some(&"Wikidata"));
    click(&mut vcx, "media-sources");
    click(&mut vcx, "media-sources");
    assert!(vcx.debug_bounds("media-order-offer").is_none());
    assert_eq!(
        b.settings.app().ordered_sources().first(),
        Some(&"Wikidata")
    );
    // Reopening the disclosure leaves focus on its heading. The first stop
    // after it is Restore order and Enter must perform the same action as a click.
    vcx.update(|window, cx| window.focus_next(cx));
    redraw(&mut vcx);
    // A native button activates on key release. dispatch_keystroke only
    // delivers the key-down part of the sequence.
    let keystroke = gpui_kit::Keystroke::parse("enter").unwrap();
    vcx.simulate_event(gpui_kit::KeyDownEvent {
        keystroke: keystroke.clone(),
        is_held: false,
        prefer_character_input: false,
    });
    vcx.simulate_event(gpui_kit::KeyUpEvent { keystroke });
    wait_for_offer(&mut vcx);
    assert!(saved().metadata_order.is_empty());
    assert_eq!(b.settings.app().ordered_sources(), METADATA_SOURCES);
    assert_eq!(b.artwork_fill_state(), initial);
    // An empty fixture must not claim to have refreshed any metadata.
    click(&mut vcx, "media-refresh-order");
    assert_eq!(b.artwork_fill_state(), initial);
    assert!(vcx.debug_bounds("media-order-offer").is_some());
    click(&mut vcx, "media-dismiss-order");
    click(&mut vcx, "media-display");
    assert!(vcx.debug_bounds("row-iroriAmbientMedia.scope").is_some());
    assert!(vcx.debug_bounds("media-sources").is_none());
    vcx.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.set_section("field:iroriSteamTitleMatch", w, cx)
        })
    });
    redraw(&mut vcx);
    assert!(vcx.debug_bounds("row-iroriSteamTitleMatch").is_some());
    assert!(vcx.debug_bounds("row-iroriAmbientMedia.scope").is_none());
}

#[gpui_kit::test]
fn source_grip_keeps_keyboard_focus_when_its_rank_changes(cx: &mut TestAppContext) {
    let (handle, _) = open(cx, |w, cx| SettingsView::new("media".into(), w, cx));
    let mut vcx = VisualTestContext::from_window(handle, cx);
    let b = vcx.read(backend);
    b.settings.update_app(|s| s.metadata_order.clear());
    vcx.simulate_resize(size(px(1600.), px(2000.)));
    redraw(&mut vcx);
    click(&mut vcx, "media-sources");
    click(&mut vcx, "media-grip-Wikidata");
    vcx.simulate_keystrokes("up");
    wait_for_offer(&mut vcx);
    assert_eq!(b.settings.app().ordered_sources()[0], "Wikidata");
    vcx.simulate_keystrokes("down");
    redraw(&mut vcx);
    wait_for_offer(&mut vcx);
    assert_eq!(b.settings.app().ordered_sources(), METADATA_SOURCES);
}

#[gpui_kit::test]
fn media_tab_dependencies_preserve_settings_and_explain_inactive_controls(cx: &mut TestAppContext) {
    let (handle, view) = open(cx, |w, cx| SettingsView::new("media".into(), w, cx));
    let mut vcx = VisualTestContext::from_window(handle, cx);
    let form = vcx.read(|cx| view.read(cx).app_form().clone());
    vcx.simulate_resize(size(px(960.), px(600.)));
    redraw(&mut vcx);
    click(&mut vcx, "media-display");
    let write = |vcx: &mut VisualTestContext, key, value| {
        vcx.update(|w, cx| form.update(cx, |f, cx| f.write_for_test(key, value, w, cx)));
        redraw(vcx);
    };
    let blocked = |vcx: &VisualTestContext, path| {
        vcx.read(|cx| {
            form.read(cx)
                .disabled_reason(crate::registry::find(path).unwrap())
                .is_some()
        })
    };
    write(
        &mut vcx,
        "iroriAmbientMedia.previewVolume",
        serde_json::json!(67),
    );
    write(
        &mut vcx,
        "iroriAmbientMedia.scope",
        serde_json::json!("off"),
    );
    assert!(blocked(&vcx, "iroriAmbientMedia.gamePreviews"));
    assert!(blocked(&vcx, "iroriAmbientMedia.musicVolume"));
    write(
        &mut vcx,
        "iroriAmbientMedia.scope",
        serde_json::json!("both"),
    );
    write(
        &mut vcx,
        "iroriAmbientMedia.gamePreviews",
        serde_json::json!(false),
    );
    assert!(
        vcx.debug_bounds("row-iroriAmbientMedia.previewVolume")
            .is_some()
    );
    assert!(blocked(&vcx, "iroriAmbientMedia.previewVolume"));
    write(
        &mut vcx,
        "iroriAmbientMedia.gamePreviews",
        serde_json::json!(true),
    );
    write(
        &mut vcx,
        "iroriAmbientMedia.previewSound",
        serde_json::json!(true),
    );
    assert!(!blocked(&vcx, "iroriAmbientMedia.previewVolume"));
    assert_eq!(
        vcx.read(backend)
            .settings
            .app()
            .ambient_media
            .preview_volume,
        67
    );
    for field in [
        "iroriAmbientMedia.collectionMusic",
        "iroriAmbientMedia.themeMusic",
    ] {
        write(&mut vcx, field, serde_json::json!(false));
    }
    assert!(blocked(&vcx, "iroriAmbientMedia.musicVolume"));
    write(
        &mut vcx,
        "iroriAmbientMedia.themeMusic",
        serde_json::json!(true),
    );
    assert!(!blocked(&vcx, "iroriAmbientMedia.musicVolume"));
}
