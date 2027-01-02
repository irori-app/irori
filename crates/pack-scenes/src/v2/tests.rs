use super::*;
use crate::surfaces::Template;
use serde_json::json;

#[test]
fn compiles_freeform_zstack_orbit_extension_slot_and_drawer() {
    let doc: CompositionV2 = serde_json::from_value(json!({
        "version": 2,
        "state": {
            "details_open": { "type": "bool", "default": false },
            "view_mode": { "type": "enum", "default": "wheel", "variants": ["wheel", "rails"] }
        },
        "drawer": {
            "id": "all-games-drawer",
            "kind": "virtual_grid",
            "trigger_label_key": "library.all_games"
        },
        "root": {
            "id": "stage",
            "kind": "stack",
            "layers": [
                {
                    "id": "hero-bg",
                    "kind": "artwork",
                    "source": "selected.hero_or_video",
                    "blur_rem": 0.25,
                    "vignette": "bottom_heavy",
                    "pointer_events": "passthrough"
                },
                {
                    "id": "hud",
                    "kind": "column",
                    "anchor": "top_left",
                    "padding_rem": 2.5,
                    "max_width_rem": 38.0,
                    "children": [
                        { "id": "logo", "kind": "logo", "fallback": "title", "max_height_rem": 5.5 },
                        {
                            "id": "meta-row",
                            "kind": "row",
                            "gap_rem": 0.75,
                            "children": [
                                { "id": "play-actions", "kind": "actions", "primary_only": false },
                                {
                                    "id": "hltb",
                                    "kind": "extension_slot",
                                    "extension_slot": {
                                        "provider": "community.hltb",
                                        "slot": "summary_pills",
                                        "fallback_text": ""
                                    },
                                    "when": "options.show_hltb && game.is_installed"
                                },
                                {
                                    "id": "toggle-details",
                                    "kind": "button",
                                    "label": "Details",
                                    "on_press": { "action": "toggle_state", "key": "details_open" }
                                }
                            ]
                        }
                    ]
                },
                {
                    "id": "main-wheel",
                    "kind": "virtual_orbit",
                    "anchor": "bottom",
                    "height_rem": 15.0,
                    "query": { "source": "filtered_library", "sort": "recent_then_title" },
                    "orbit": { "visible": 9, "follow_selection": true, "curve": "arc" },
                    "focus_neighbors": { "up": "play-actions" },
                    "variants": [
                        { "input_mode": "gamepad", "scale": 1.05 }
                    ]
                }
            ]
        }
    }))
    .unwrap();

    let prepared = doc.compile(Template::Library).unwrap();
    assert_eq!(prepared.node_count, 9);
    assert!(prepared.drawer.is_some());

    let mut state = SceneState::from_decls(&prepared.state);
    assert_eq!(state.get("details_open"), Some(&StateValue::Bool(false)));
    assert!(state.apply(
        &prepared.state,
        &StateAction::ToggleState {
            key: "details_open".into()
        }
    ));
    assert_eq!(state.get("details_open"), Some(&StateValue::Bool(true)));
    assert!(state.apply(
        &prepared.state,
        &StateAction::ToggleState {
            key: "view_mode".into()
        }
    ));
    assert_eq!(
        state.get("view_mode"),
        Some(&StateValue::Enum("rails".into()))
    );
}

#[test]
fn expr_evaluates_typed_bindings_and_rejects_unknown_paths() {
    let expr = Expr::parse(
        "game.is_installed && game.playtime_mins >= 60 && ('RPG' in game.genres) && options.show_badges && state.panel == 'open'",
    )
    .unwrap();

    let genres = vec!["Action".into(), "RPG".into()];
    let game = GameBinding {
        title: "Chrono",
        is_installed: true,
        playtime_mins: 120,
        genres: &genres,
        ..Default::default()
    };
    let mut opts = BTreeMap::new();
    opts.insert("show_badges".into(), json!(true));
    let mut decls = BTreeMap::new();
    decls.insert(
        "panel".into(),
        StateDecl::Enum {
            default: "open".into(),
            variants: vec!["open".into(), "closed".into()],
        },
    );
    let state = SceneState::from_decls(&decls);

    let ctx = EvalContext {
        game: Some(&game),
        options: Some(&opts),
        state: Some(&state),
        ..Default::default()
    };
    assert!(expr.eval_bool(&ctx));

    assert!(Expr::parse("game.secret_token == 'x'").is_err());
    assert!(Expr::parse("window.eval('1')").is_err());
}

#[test]
fn ext_data_bindings_support_conditions_templates_and_meters() {
    let mut ext_data = ExtDataMap::new();
    let mut pulse = BTreeMap::new();
    pulse.insert("score".into(), json!(84));
    pulse.insert("rank".into(), json!("Gold"));
    pulse.insert("active".into(), json!(true));
    pulse.insert(
        "status".into(),
        json!({ "id": "mastered", "label": "Mastered" }),
    );
    ext_data.insert("community.pulse-provider".into(), pulse);

    let game = GameBinding {
        title: "Hades",
        ..Default::default()
    };
    let ctx = EvalContext {
        game: Some(&game),
        ext_data: Some(&ext_data),
        ..Default::default()
    };

    let cond = Expr::parse(
        "ext.community.pulse-provider.active && ext.community.pulse-provider.score >= 80 && ext.community.pulse-provider.status == 'Mastered'",
    )
    .unwrap();
    assert!(cond.eval_bool(&ctx));
    assert_eq!(
        expand_template(
            "{game.title}: {ext.community.pulse-provider.rank} ({ext.community.pulse-provider.score|percent}){ext.missing.key}",
            &ctx
        ),
        "Hades: Gold (84%)"
    );

    let doc: CompositionV2 = serde_json::from_value(json!({
        "version": 2,
        "root": {
            "id": "root",
            "kind": "column",
            "children": [
                {
                    "id": "meter",
                    "kind": "progress",
                    "source": "ext.community.pulse-provider.score",
                    "when": "ext.community.pulse-provider.active"
                }
            ]
        }
    }))
    .unwrap();
    let prepared = doc.compile(Template::Library).unwrap();
    let meter = &prepared.root.children[0];
    assert_eq!(
        meter.source_field,
        Some(FieldRef::ExtData {
            ext_id: "community.pulse-provider".into(),
            key: "score".into(),
        })
    );
    assert_eq!(
        ctx.resolve(meter.source_field.as_ref().unwrap()).as_f64(),
        Some(84.0)
    );

    for invalid in [
        "ext.onlyone",
        "ext..key",
        "ext.bad..id.key",
        "ext.UPPER.key",
        "ext.ok.bad key",
    ] {
        assert!(FieldRef::parse(invalid).is_err(), "{invalid}");
    }
}

#[test]
fn enforces_v2_depth_and_layer_caps() {
    let layers: Vec<serde_json::Value> = (0..=MAX_LAYERS_V2)
        .map(|i| json!({ "id": format!("layer-{i}"), "kind": "spacer" }))
        .collect();
    let too_many_layers: CompositionV2 = serde_json::from_value(json!({
        "version": 2,
        "root": { "id": "root", "kind": "stack", "layers": layers }
    }))
    .unwrap();
    assert!(too_many_layers.compile(Template::Library).is_err());

    let mut nested = json!({ "id": "leaf", "kind": "spacer" });
    for i in 0..=MAX_DEPTH_V2 {
        nested = json!({ "id": format!("box-{i}"), "kind": "column", "children": [nested] });
    }
    let too_deep: CompositionV2 =
        serde_json::from_value(json!({ "version": 2, "root": nested })).unwrap();
    assert!(too_deep.compile(Template::Library).is_err());
}

#[test]
fn missing_game_and_expression_boundaries() {
    let ctx = EvalContext::default();
    assert_eq!(
        ctx.resolve(&FieldRef::GameIsInstalled),
        BoundValue::Bool(false)
    );
    assert_eq!(ctx.resolve(&FieldRef::GameTitle), BoundValue::Null);
    let expr = Expr::parse(r#"-2.5 <= -2 && 3 >= 1 && "A\"B" == 'A"B' && !game.has_logo"#).unwrap();
    assert!(expr.eval_bool(&ctx));
    for invalid in [
        "game.title = 'x'",
        "'unfinished\\",
        "-",
        "1.2.3",
        "true & false",
        "true | false",
    ] {
        assert!(Expr::parse(invalid).is_err(), "{invalid}");
    }
}

#[test]
fn sparse_nodes_keep_wire_values_and_reject_unknown_fields() {
    let raw = json!({
        "id":"hero", "kind":"title", "z_index":0,
        "inset":{"left_rem":0.0}, "primary_only":false,
        "variants":[{"focused":false,"opacity":0.0}],
        "focus_neighbors":{"up":"hero"}
    });
    let node: NodeV2 = serde_json::from_value(raw.clone()).unwrap();
    assert_eq!(serde_json::to_value(node).unwrap(), raw);
    for invalid in [
        json!({"kind":"title"}),
        json!({"id":"hero"}),
        json!({"id":"hero","kind":"title","future":false}),
        json!({"id":"hero","kind":"title","variants":[{"future":true}]}),
    ] {
        assert!(serde_json::from_value::<NodeV2>(invalid).is_err());
    }
}

#[test]
fn compiler_counts_nodes_and_rejects_duplicate_or_excess_ids() {
    let children: Vec<_> = (1..MAX_NODES_V2)
        .map(|i| json!({"id":format!("item-{i}"),"kind":"spacer"}))
        .collect();
    let mut doc: CompositionV2 = serde_json::from_value(json!({
        "version":2, "root":{"id":"root","kind":"column","children":children}
    }))
    .unwrap();
    assert_eq!(
        doc.compile(Template::Library).unwrap().node_count,
        MAX_NODES_V2
    );
    let next: NodeV2 = serde_json::from_value(json!({"id":"extra","kind":"title"})).unwrap();
    doc.root.children.push(next);
    assert!(
        doc.compile(Template::Library)
            .unwrap_err()
            .to_string()
            .contains("exceeds")
    );
    doc.root.children.pop();
    doc.root.id = "item-1".into();
    assert!(
        doc.compile(Template::Library)
            .unwrap_err()
            .to_string()
            .contains("duplicate")
    );
}
