use super::*;
use irori_ui::{
    pack_theme::{scenes::Preset, stage_active_pack},
    theme_registry::Template,
};

#[gpui_kit::test]
fn game_scene_keeps_native_action_and_returns_to_original(cx: &mut TestAppContext) {
    let _guard = crate::lock_test_settings();
    cx.executor().allow_parking();
    let game = make_game("scene-test", "Solstice");
    let id = game.id();
    let b = start_backend(vec![game], "Clouds above a quiet valley.".into());
    let choose = |layout, side| {
        b.settings.update_app(|s| {
            s.ui.scenes.update("desktop.game", |c| {
                c.layout = layout;
                c.motion = true;
                c.cover_right = side;
            })
        })
    };
    choose(true, Some(true));
    let mut pack = region_pack(true);
    let mut design = Preset::Compact.scene(Template::Game);
    design.options.cover_right = Some(false);
    pack.manifest
        .extra
        .insert("scenes".into(), serde_json::json!({"desktop.game":design}));
    let (handle, _) = cx.update(|cx| {
        gpui_kit::init(cx);
        cx.set_reduce_motion(true);
        irori_ui::init(b.clone(), cx);
        crate::init(cx);
        stage_active_pack(Some(pack), cx);
        gpui_kit::open_window(window_options_1440(), cx, |w, cx| {
            cx.new(|cx| GamePage::new(id, w, cx))
        })
        .unwrap()
    });
    let mut v = VisualTestContext::from_window(handle, cx);
    let draw = |v: &mut VisualTestContext| {
        settle();
        v.run_until_parked();
        for _ in 0..3 {
            v.update(|w, cx| {
                w.refresh();
                let _ = w.draw(cx);
            });
        }
        assert!(v.debug_bounds("game-primary-action").is_some());
        (
            v.debug_bounds("scene-cover"),
            v.debug_bounds("scene-information"),
        )
    };
    let (cover, info) = draw(&mut v);
    assert!(
        cover.unwrap().left() >= info.unwrap().right(),
        "{cover:?} {info:?}"
    );
    choose(true, Some(false));
    let (cover, info) = draw(&mut v);
    assert!(
        cover.unwrap().right() <= info.unwrap().left(),
        "{cover:?} {info:?}"
    );
    choose(false, None);
    assert_eq!(draw(&mut v), (None, None));
    assert!(v.debug_bounds("game-focus-body").is_some());
}

#[gpui_kit::test]
fn game_scene_moves_only_after_reorder_and_stops_on_reduced_motion(cx: &mut TestAppContext) {
    use irori_ui::pack_theme::scenes::motion::{Event, Motion, Rule};
    let _guard = crate::lock_test_settings();
    cx.executor().allow_parking();
    let game = make_game("scene-motion", "Solstice");
    let id = game.id();
    let b = start_backend(vec![game], "A quiet valley.".into());
    b.settings.update_app(|s| {
        s.ui.reduce_motion = false;
        s.disable_animations = false;
        s.ui.scenes.update("desktop.game", |c| {
            c.layout = true;
            c.motion = true;
            c.cover_right = Some(false);
        });
    });
    let mut pack = region_pack(true);
    let mut design = Preset::Compact.scene(Template::Game);
    design.options.cover_right = Some(false);
    design.motion = Some(Motion {
        version: 1,
        rules: vec![Rule::preset(Event::Move, "cover", true)],
    });
    pack.manifest
        .extra
        .insert("scenes".into(), serde_json::json!({"desktop.game":design}));
    let (handle, _) = cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(b.clone(), cx);
        crate::init(cx);
        cx.set_reduce_motion(false);
        stage_active_pack(Some(pack), cx);
        gpui_kit::open_window(window_options_1440(), cx, |w, cx| {
            cx.new(|cx| GamePage::new(id, w, cx))
        })
        .unwrap()
    });
    let mut v = VisualTestContext::from_window(handle, cx);
    let draw = |v: &mut VisualTestContext| {
        v.update(|w, cx| {
            w.refresh();
            w.draw(cx).clear(cx);
        });
    };
    settle();
    v.run_until_parked();
    for _ in 0..3 {
        draw(&mut v);
    }
    let first = v.debug_bounds("scene-cover").expect("left cover");
    assert!(
        v.debug_bounds("game-moving-cover").is_none(),
        "no move on entry"
    );
    // Inspect the first frame in the same turn as the model change.
    // Draining the executor first can finish the short cue under load.
    let move_cover = |v: &mut VisualTestContext, right| {
        v.update(|w, cx| {
            let settings = irori_ui::models(cx).settings.clone();
            settings.update(cx, |s, cx| {
                Arc::make_mut(&mut s.app)
                    .ui
                    .scenes
                    .update("desktop.game", |c| {
                        c.cover_right = Some(right);
                    });
                cx.notify();
            });
            w.refresh();
            w.draw(cx).clear(cx);
        });
    };
    move_cover(&mut v, true);
    let right = v.debug_bounds("scene-cover").expect("right cover");
    assert!(right.left() > first.right());
    assert!(
        v.debug_bounds("game-moving-cover").is_some(),
        "missing native move cue"
    );
    let action = v
        .debug_bounds("game-primary-action")
        .expect("action during move");
    v.update(|_, cx| cx.set_reduce_motion(true));
    draw(&mut v);
    assert!(v.debug_bounds("game-moving-cover").is_none());
    assert_eq!(v.debug_bounds("game-primary-action"), Some(action));
    v.update(|_, cx| cx.set_reduce_motion(false));
    draw(&mut v);
    assert!(
        v.debug_bounds("game-moving-cover").is_none(),
        "stale cue replayed"
    );
    // A window manager can suppress all draws while a window is hidden.
    move_cover(&mut v, false);
    assert!(v.debug_bounds("game-moving-cover").is_some());
    let final_target = v.debug_bounds("game-primary-action").unwrap();
    v.simulate_visibility_change(gpui_kit::WindowVisibility::Hidden);
    v.simulate_visibility_change(gpui_kit::WindowVisibility::Visible);
    draw(&mut v);
    assert!(
        v.debug_bounds("game-moving-cover").is_none(),
        "move resumed after hide"
    );
    assert_eq!(v.debug_bounds("game-primary-action"), Some(final_target));
    move_cover(&mut v, true);
    assert!(
        v.debug_bounds("game-moving-cover").is_some(),
        "fresh move was suppressed"
    );
}

#[gpui_kit::test]
fn game_scene_renders_achievements_only_in_the_requested_slot(cx: &mut TestAppContext) {
    let _guard = crate::lock_test_settings();
    cx.executor().allow_parking();
    let game = make_game("scene-achievements", "Solstice");
    let id = game.id();
    let b = start_backend(vec![game], "Clouds above a quiet valley.".into());
    b.settings
        .update_app(|s| s.ui.scenes.update("desktop.game", |c| c.layout = true));
    let set_design = |preset: Preset, cx: &mut gpui_kit::App| {
        let mut pack = region_pack(true);
        let design = preset.scene(Template::Game);
        pack.manifest
            .extra
            .insert("scenes".into(), serde_json::json!({"desktop.game":design}));
        stage_active_pack(Some(pack), cx);
    };
    let (handle, page) = cx.update(|cx| {
        gpui_kit::init(cx);
        cx.set_reduce_motion(true);
        irori_ui::init(b.clone(), cx);
        crate::init(cx);
        set_design(Preset::Compact, cx);
        gpui_kit::open_window(window_options_1440(), cx, |w, cx| {
            cx.new(|cx| GamePage::new(id, w, cx))
        })
        .unwrap()
    });
    let mut v = VisualTestContext::from_window(handle, cx);
    settle();
    v.run_until_parked();
    let draw = |v: &mut VisualTestContext| {
        v.update(|w, cx| {
            page.update(cx, |p, cx| {
                p.set_achievements_for_test(vec![irori_core::Achievement {
                    id: "first".into(),
                    visible: true,
                    ..Default::default()
                }]);
                cx.notify();
            });
            for _ in 0..2 {
                w.refresh();
                w.draw(cx).clear(cx);
            }
        });
    };
    draw(&mut v);
    let card = v.debug_bounds("focus-bento-achievements").unwrap();
    let slot = v.debug_bounds("scene-achievements").unwrap();
    assert!(slot.contains(&card.center()));
    assert!(slot.top() >= v.debug_bounds("scene-information").unwrap().bottom());
    v.update(|_, cx| set_design(Preset::Blank, cx));
    draw(&mut v);
    assert!(v.debug_bounds("scene-information").is_some());
    assert!(v.debug_bounds("focus-bento-achievements").is_none());
    v.update(|_, cx| stage_active_pack(None, cx));
    draw(&mut v);
    assert!(v.debug_bounds("scene-information").is_none());
    assert!(v.debug_bounds("focus-bento-achievements").is_some());
}

// A late metadata row can shift the whole composition between the first
// and last measurement. Establish the baseline only after loading and layout.
fn wait_for_scene_layout(v: &mut VisualTestContext, page: &gpui_kit::Entity<GamePage>) {
    let mut previous = None;
    for _ in 0..80 {
        v.run_until_parked();
        let _ = v.refresh();
        if v.read(|cx| page.read(cx).scene_data_ready_for_test()) {
            let action = v.debug_bounds("game-primary-action");
            if action.is_some() && previous == action {
                return;
            }
            previous = action;
        }
        settle();
    }
    panic!("game scene did not finish loading and settle");
}

#[gpui_kit::test]
fn decorative_offsets_use_the_rendered_stage_and_do_not_move_game_actions(cx: &mut TestAppContext) {
    let _guard = crate::lock_test_settings();
    cx.executor().allow_parking();
    let game = make_game("stage-test", "Solstice");
    let id = game.id();
    let b = start_backend(vec![game], "Clouds above a quiet valley.".into());
    b.settings
        .update_app(|s| s.ui.scenes.update("desktop.game", |c| c.layout = true));
    let pack = |position| {
        let mut pack = region_pack(true);
        let mut design = Preset::Cinema.scene(Template::Game);
        let root = &mut design.composition.as_mut().unwrap().root;
        let stage = &mut root.find_mut("stage").unwrap().style;
        stage.aspect = Some(1.8);
        stage.inset = Some(1.);
        let banner = &mut root.find_mut("banner").unwrap().style;
        banner.height = Some(8.);
        banner.y_percent = Some(position);
        pack.manifest
            .extra
            .insert("scenes".into(), serde_json::json!({"desktop.game":design}));
        pack
    };
    let (handle, page) = cx.update(|cx| {
        gpui_kit::init(cx);
        cx.set_reduce_motion(true);
        irori_ui::init(b.clone(), cx);
        crate::init(cx);
        stage_active_pack(Some(pack(0)), cx);
        gpui_kit::open_window(window_options_1440(), cx, |w, cx| {
            cx.new(|cx| GamePage::new(id, w, cx))
        })
        .unwrap()
    });
    let mut v = VisualTestContext::from_window(handle, cx);
    wait_for_scene_layout(&mut v, &page);
    let mut anchor = None;
    for position in [0, 50, 100, 0] {
        v.update(|_, cx| stage_active_pack(Some(pack(position)), cx));
        settle();
        v.run_until_parked();
        let rem = v.update(|w, cx| {
            for _ in 0..3 {
                w.refresh();
                let _ = w.draw(cx);
            }
            f32::from(w.rem_size())
        });
        let stage = v.debug_bounds("scene-stage").unwrap();
        let banner = v.debug_bounds("scene-banner").unwrap();
        let action = v.debug_bounds("game-primary-action").unwrap();
        let free = f32::from(stage.size.height - banner.size.height) - 2. * rem;
        let y = f32::from(banner.top() - stage.top());
        let expected = rem + f32::from(position) * free / 100.;
        assert!(free > rem * 10.);
        assert!((y - expected).abs() <= 1., "{position}%: {y} != {expected}");
        assert_eq!(*anchor.get_or_insert(action), action);
    }
}

#[gpui_kit::test]
fn anchored_native_action_stays_inside_its_merged_grid_cell(cx: &mut TestAppContext) {
    let _guard = crate::lock_test_settings();
    cx.executor().allow_parking();
    let game = make_game("stage-test", "Solstice");
    let id = game.id();
    let b = start_backend(vec![game], "Clouds above a quiet valley.".into());
    b.settings
        .update_app(|s| s.ui.scenes.update("desktop.game", |c| c.layout = true));
    let pack = |position| {
        let mut pack = region_pack(true);
        let design = serde_json::json!({"composition":{"version":1,"root":{
        "id":"root","kind":"grid","style":{"columns":3,"cell_min":12,"gap":1},
        "children":[
            {"id":"cover","kind":"cover","style":{"grid_column":1,"row_span":2,"height":10}},
            {"id":"title","kind":"title","style":{"grid_column":2,"span":2}},
            {"id":"stage","kind":"stack","style":{"grid_row":2,"grid_column":2,"span":2,"height":15},"children":[
                {"id":"actions","kind":"actions","style":{"width_percent":70,"x_percent":position,"y_percent":position}}
            ]},
            {"id":"information","kind":"information","style":{"grid_row":3,"span":3}}
        ]}}});
        pack.manifest
            .extra
            .insert("scenes".into(), serde_json::json!({"desktop.game":design}));
        pack
    };
    let (handle, page) = cx.update(|cx| {
        gpui_kit::init(cx);
        cx.set_reduce_motion(true);
        irori_ui::init(b.clone(), cx);
        crate::init(cx);
        stage_active_pack(Some(pack(0)), cx);
        gpui_kit::open_window(window_options_1440(), cx, |w, cx| {
            cx.new(|cx| GamePage::new(id, w, cx))
        })
        .unwrap()
    });
    let mut v = VisualTestContext::from_window(handle, cx);
    wait_for_scene_layout(&mut v, &page);
    let mut first = None;
    for position in [0, 50, 100, 0] {
        v.update(|_, cx| stage_active_pack(Some(pack(position)), cx));
        settle();
        v.run_until_parked();
        let rem = v.update(|w, cx| {
            for _ in 0..3 {
                w.refresh();
                let _ = w.draw(cx);
            }
            f32::from(w.rem_size())
        });
        let stage = v.debug_bounds("scene-stage").unwrap();
        let action = v.debug_bounds("game-primary-action").unwrap();
        let cover = v.debug_bounds("scene-cover").unwrap();
        let info = v.debug_bounds("scene-information").unwrap();
        assert!(stage.left() >= cover.right() && stage.bottom() <= info.top());
        assert!(action.left() >= stage.left() && action.right() <= stage.right());
        assert!(action.top() >= stage.top() && action.bottom() <= stage.bottom());
        let origin = first.get_or_insert(action);
        if position == 0 {
            assert_eq!(*origin, action);
        } else {
            assert!(f32::from(action.left() - origin.left()) > rem);
            assert!(f32::from(action.top() - origin.top()) > rem);
        }
    }
}
