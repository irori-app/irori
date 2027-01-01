//! Native controls and keyboard commands share the same session.
use super::*;
use gpui_kit::{Modifiers, MouseButton, ScrollDelta, ScrollWheelEvent, point};

fn compact(p: &mut Player<'_>) {
    click(p.v, "scene-option-2-2");
    click(p.v, "scene-option-0-1");
    click(p.v, "scene-option-4-2");
    assert!(p.read(|ws| ws.selected == "cover"));
}

#[gpui_kit::test]
fn side_panels_and_focus_give_the_canvas_space_without_edits(cx: &mut TestAppContext) {
    let (mut v, view, _backend) = layout_player(cx);
    let mut p = Player { v: &mut v, view };
    compact(&mut p);
    let before = p.design();
    let w = |p: &mut Player<'_>| p.v.debug_bounds("scene-drop-area").unwrap().size.width;
    let original = w(&mut p);
    click(p.v, "studio-toggle-tree");
    let one = w(&mut p);
    assert!(one > original);
    click(p.v, "studio-toggle-inspector");
    assert!(w(&mut p) > one);
    click(p.v, "studio-toggle-tree");
    click(p.v, "studio-toggle-inspector");
    assert_eq!(w(&mut p), original);
    click(p.v, "canvas-focus");
    assert!(p.read(|ws| ws.focus_mode()));
    assert!(p.v.debug_bounds("studio-layout").is_none());
    p.press(gamepad::Back);
    assert!(!p.read(|ws| ws.focus_mode()));
    assert_eq!(p.design(), before);
}

#[gpui_kit::test]
fn locks_protect_the_inspector_and_hide_resize_handles(cx: &mut TestAppContext) {
    let (mut v, view, _backend) = layout_player(cx);
    let mut p = Player { v: &mut v, view };
    compact(&mut p);
    let before = p.design();
    click(p.v, "studio-layer-lock-cover");
    assert!(p.read(|ws| ws.locked("cover")));
    assert!(p.v.debug_bounds("scene-height").is_none());
    p.v.update(|w, cx| {
        p.view
            .update(cx, |ed, cx| ed.invoke(Action::Change(Edit::Remove), w, cx))
    });
    assert_eq!(before, p.design());
    click(p.v, "studio-quick-lock-cover");
    assert!(!p.read(|ws| ws.locked("cover")));
    click(p.v, "studio-quick-align-cover");
    assert_ne!(before, p.design());
    p.press(gamepad::Alt);
    assert_eq!(before, p.design());
}

#[gpui_kit::test]
fn hidden_and_visible_are_reversible_from_the_tree(cx: &mut TestAppContext) {
    let (mut v, view, _backend) = layout_player(cx);
    let mut p = Player { v: &mut v, view };
    compact(&mut p);
    let before = p.design();
    assert!(p.v.debug_bounds("studio-layer-eye-title").is_none());
    click(p.v, "studio-layer-eye-media");
    assert_ne!(before, p.design());
    assert!(p.read(|ws| ws.selected == "media"));
    p.press(gamepad::Alt);
    assert_eq!(before, p.design());
}

#[gpui_kit::test]
fn wheel_respects_ordinary_scrolling_and_zoom_limits(cx: &mut TestAppContext) {
    let (mut v, view, _backend) = layout_player(cx);
    let mut p = Player { v: &mut v, view };
    compact(&mut p);
    let before = p.design();
    for (control, dy, expected) in [(false, 1., 100), (true, 1., 105), (true, -1., 100)] {
        p.v.update(|w, cx| {
            p.view.update(cx, |ed, cx| {
                ed.wheel_zoom(
                    &ScrollWheelEvent {
                        delta: ScrollDelta::Lines(point(0., dy)),
                        modifiers: Modifiers {
                            control,
                            ..Default::default()
                        },
                        ..Default::default()
                    },
                    w,
                    cx,
                )
            })
        });
        assert_eq!(p.read(|ws| ws.zoom), expected);
    }
    assert_eq!(before, p.design());
}

#[gpui_kit::test]
fn desktop_samples_and_opacity_are_undoable(cx: &mut TestAppContext) {
    let (mut v, view, _backend) = layout_player(cx);
    let mut p = Player { v: &mut v, view };
    let original = p.design();
    click(p.v, "studio-desktop");
    click(p.v, "studio-next");
    click(p.v, "studio-material-4-3");
    assert_eq!(p.design().draft.desktop.font, "mono");
    let before = p.design();
    let at = p.v.debug_bounds("studio-opacity-bar").unwrap().center();
    p.v.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
    p.v.run_until_parked();
    assert_eq!(p.design(), before);
    p.v.simulate_mouse_up(at, MouseButton::Left, Modifiers::default());
    p.v.run_until_parked();
    assert_ne!(
        p.design().draft.desktop.opacity,
        before.draft.desktop.opacity
    );
    p.v.simulate_keystrokes("ctrl-z");
    p.v.run_until_parked();
    assert_eq!(p.design(), before);
    p.v.simulate_keystrokes("ctrl-z");
    p.v.run_until_parked();
    assert_eq!(p.design(), original);
}

#[gpui_kit::test]
fn welcome_does_not_replace_a_working_draft(cx: &mut TestAppContext) {
    let (mut v, view, _backend) = layout_player(cx);
    let mut p = Player { v: &mut v, view };
    compact(&mut p);
    let before = p.design();
    for (tag, page) in [
        ("studio-welcome-looks", Page::Looks),
        ("studio-welcome-projects", Page::Start),
        ("studio-welcome-create", Page::Layout),
    ] {
        p.v.update(|w, cx| p.view.update(cx, |ed, cx| ed.welcome(w, cx)));
        p.v.run_until_parked();
        if let Some(art) = p.v.debug_bounds("studio-project-cover-1") {
            let title = p.v.debug_bounds("studio-entry-title-2").unwrap();
            assert!(art.bottom() <= title.top());
        }
        click(p.v, tag);
        assert!(p.v.update(|_, cx| {
            p.view
                .read(cx)
                .studio
                .as_ref()
                .is_some_and(|s| s.pane == page && !s.welcome)
        }));
        assert_eq!(p.design(), before);
    }
}

#[gpui_kit::test]
fn visual_library_entry_trial_and_undo_share_the_desktop_draft(cx: &mut TestAppContext) {
    let (mut v, view, _backend) = layout_player(cx);
    let mut p = Player { v: &mut v, view };
    let before = p.design();
    click(p.v, "studio-compose");
    assert_eq!(p.design(), before);
    click(p.v, "starter-0");
    if p.v.debug_bounds("confirm-library").is_some() {
        click(p.v, "confirm-library");
    }
    let template = p.design();
    assert_ne!(template, before);
    for id in [
        "addons.compose.orbit",
        "addons.scene.motion",
        "addons.compose.rules",
        "addons.compose.context",
        "addons.compose.preview",
        "shelf-next",
        "shelf-toggle",
    ] {
        click(p.v, id);
    }
    assert_eq!(p.design(), template);
    click(p.v, "addons.scene.simple");
    click(p.v, "library.toolbar.list");
    assert_ne!(p.design(), template);
    click(p.v, "studio-undo");
    assert_eq!(p.design(), template);
    click(p.v, "studio-undo");
    assert_eq!(p.design(), before);
    click(p.v, "studio-compose");
}

#[gpui_kit::test]
fn motion_handle_survives_redraw_and_commits_only_on_drop(cx: &mut TestAppContext) {
    let (mut v, view, _backend) = layout_player(cx);
    let mut p = Player { v: &mut v, view };
    click(p.v, "studio-compose");
    click(p.v, "starter-0");
    if p.v.debug_bounds("confirm-library").is_some() {
        click(p.v, "confirm-library");
    }
    click(p.v, "addons.compose.orbit");
    let before = p.design();
    let at = p.v.debug_bounds("orbit-knot-1").unwrap().center();
    let m = MouseButton::Left;
    let mods = Modifiers::default();
    p.v.simulate_mouse_down(at, m, mods);
    p.v.update(|w, _| w.refresh());
    p.v.run_until_parked();
    p.v.simulate_mouse_move(at + point(px(7.), px(4.)), m, mods);
    p.v.run_until_parked();
    let dest = at + point(px(-23.), px(26.));
    p.v.simulate_mouse_move(dest, m, mods);
    p.v.run_until_parked();
    assert_eq!(p.design(), before);
    p.v.simulate_mouse_up(dest, m, mods);
    p.v.run_until_parked();
    let doc = p.design();
    let knot = |doc: &Design| {
        doc.scenes["desktop.library"]
            .cards
            .as_ref()
            .unwrap()
            .layouts[3]
            .orbit
            .as_ref()
            .unwrap()
            .states["focus"]
            .path[1]
    };
    let [x, y, _] = knot(&doc);
    assert!(x < 0.35 && x > 0.1 && y > 0.42 && y < 0.95, "{x},{y}");
    click(p.v, "studio-undo");
    assert_eq!(p.design(), before);
}

#[gpui_kit::test]
fn widget_images_cancel_commit_and_undo_in_one_project(cx: &mut TestAppContext) {
    use crate::host::settings::widgets::GameImage;
    let (mut v, view, _backend) = layout_player(cx);
    let mut p = Player { v: &mut v, view };
    let original = p.design();
    for end in ["widgets-cancel", "widgets-apply"] {
        for id in [
            "studio-widgets",
            "desk-tab-2",
            "scope-grid",
            "picture-Icon",
            end,
        ] {
            click(p.v, id);
        }
        if end == "widgets-cancel" {
            assert_eq!(p.design(), original);
        } else {
            let design = p.design();
            let images = &design
                .scenes
                .get("desktop.library")
                .unwrap()
                .widgets
                .as_ref()
                .unwrap()
                .desk
                .images;
            assert_eq!(images.resolve("grid", None, None), GameImage::Icon);
            assert_eq!(images.resolve("list", None, None), GameImage::Auto);
            click(p.v, "studio-undo");
            assert_eq!(p.design(), original);
        }
    }
}

#[gpui_kit::test]
fn widget_escape_returns_to_the_same_project(cx: &mut TestAppContext) {
    let (mut v, view, _backend) = layout_player(cx);
    let mut p = Player { v: &mut v, view };
    let original = p.design();
    click(p.v, "studio-widgets");
    click(p.v, "desk-tab-2");
    click(p.v, "picture-Icon");
    p.v.simulate_keystrokes("escape");
    p.v.run_until_parked();
    assert!(p.v.update(|_, cx| p.view.read(cx).widgets.is_none()));
    assert_eq!(p.design(), original);
    click(p.v, "studio-widgets");
    click(p.v, "widgets-cancel");
}

fn images_project() -> Design {
    let mut d = Design::template().unwrap();
    let manifest: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../packs/examples/community.irori-icones/manifest.json"
    )))
    .unwrap();
    d.scenes = serde_json::from_value(manifest["scenes"].clone()).unwrap();
    d
}

#[gpui_kit::test]
fn recipes_commit_inherit_undo_and_jump_from_review(cx: &mut TestAppContext) {
    use crate::host::settings::widgets::GameImage;
    let (mut v, view, _backend) = layout_player(cx);
    let mut p = Player { v: &mut v, view };
    let before = images_project();
    p.v.update(|w, cx| {
        p.view.update(cx, |ed, cx| {
            ed.session = Session::new(before.clone());
            ed.change_page(Page::Compare, w, cx);
        })
    });
    click(p.v, "studio-deps");
    click(p.v, "review-link-0");
    assert!(p.v.debug_bounds("recipe-cinema").is_some());
    for id in ["recipe-cinema", "picture-Banner", "widgets-apply"] {
        click(p.v, id);
    }
    let edited = p.design();
    let panel = edited
        .scenes
        .get("desktop.library")
        .unwrap()
        .widgets
        .as_ref()
        .unwrap();
    assert_eq!(
        panel.desk.images.resolve("grid", Some("cinema"), None),
        GameImage::Banner
    );
    assert_eq!(
        panel.desk.images.resolve("grid", None, None),
        GameImage::Icon
    );
    for id in [
        "studio-widgets",
        "desk-tab-2",
        "recipe-cinema",
        "picture-inherit",
        "widgets-apply",
    ] {
        click(p.v, id);
    }
    assert_eq!(p.design(), before);
    click(p.v, "studio-undo");
    assert_eq!(p.design(), edited);
}

#[gpui_kit::test]
fn recent_thumbnail_opens_the_saved_project_without_changing_the_original(cx: &mut TestAppContext) {
    let (mut v, view, _backend) = layout_player(cx);
    let p = Player { v: &mut v, view };
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("r42.irori-draft");
    let mut d = Design::template().unwrap();
    d.draft.name = "Example".into();
    d.save_new(&path).unwrap();
    let raw = std::fs::read(&path).unwrap();
    p.v.update(|w, cx| {
        p.view.update(cx, |ed, cx| {
            ed.recent = crate::appearance::recent::updated(&[], &path, &d);
            ed.welcome(w, cx);
        })
    });
    click(p.v, "recent-first");
    settle(p.v, &p.view);
    assert!(p.v.update(|_, cx| p.view.read(cx).studio.as_ref().is_some_and(|s| !s.welcome)));
    assert_eq!(std::fs::read(path).unwrap(), raw);
}

#[gpui_kit::test]
fn library_preview_is_ephemeral_and_layout_edits_undo_together(cx: &mut TestAppContext) {
    use crate::host::settings::widgets::{Entrance, Mask, Pane, Rail};
    let (mut v, view, _backend) = layout_player(cx);
    let mut p = Player { v: &mut v, view };
    let original = p.design();
    for id in [
        "studio-widgets",
        "desk-tab-5",
        "shelf-Panel",
        "shelf-live",
        "shelf-samples",
        "widgets-cancel",
    ] {
        click(p.v, id);
    }
    assert_eq!(p.design(), original);
    for id in [
        "studio-widgets",
        "desk-tab-5",
        "shelf-Classic",
        "stage-open",
        "stage-add-Left",
        "stage-width-30",
        "stage-rail-Floating",
        "stage-motion-Curtain",
        "stage-mask-Arch",
        "stage-shadow",
        "widgets-apply",
    ] {
        click(p.v, id);
    }
    let edited = p.design();
    let stage = edited
        .scenes
        .get("desktop.library")
        .unwrap()
        .widgets
        .as_ref()
        .unwrap()
        .desk
        .stage
        .as_deref()
        .unwrap();
    assert_eq!(stage.rail, Rail::Floating);
    assert_eq!(stage.entrance, Entrance::Curtain);
    assert_eq!(stage.mask, Mask::Arch);
    assert!(stage.shadow);
    assert_eq!(stage.panes[&Pane::Left][2], 30);
    click(p.v, "studio-undo");
    assert_eq!(p.design(), original);
}

#[gpui_kit::test]
fn library_toolbar_cancel_keeps_the_project_unchanged(cx: &mut TestAppContext) {
    let (mut v, view, _backend) = layout_player(cx);
    let mut p = Player { v: &mut v, view };
    let original = p.design();
    for id in [
        "studio-library",
        "bar-slot-2",
        "bar-down",
        "bar-wide",
        "bar-tall",
        "bar-reset",
        "bar-cancel",
    ] {
        click(p.v, id);
    }
    assert!(p.v.debug_bounds("bar-preview").is_none());
    assert_eq!(p.design(), original);
}
