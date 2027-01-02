use serde_json::json;

use super::validate::parse_surface;
use super::*;

#[test]
fn parses_all_six_surfaces_and_responsive_layout() {
    let page = parse_surface(
        "demo.ext",
        "planner",
        json!({
            "kind": "page",
            "title": "Game Night",
            "maxWidth": 1280,
            "body": [
                {
                    "type": "layout",
                    "direction": "row",
                    "minItemWidth": 200,
                    "gap": "tight",
                    "background": "panel",
                    "backgroundImage": { "src": "game-hero:steam_1", "fit": "cover", "opacity": 0.3, "positionX": 0.5, "positionY": 0.0 },
                    "border": true,
                    "padding": 16,
                    "radius": 12,
                    "children": [
                        { "type": "stat", "label": "Rounds", "value": "3", "tone": "accent" },
                        { "type": "badge", "text": "Live", "size": "sm", "previewFor": "rounds", "tone": "success" },
                        { "type": "disclosure", "id": "opts", "title": "Options", "children": [
                            { "type": "number", "name": "mins", "label": "Minutes", "value": 25, "min": 5, "max": 90, "step": 5 },
                            { "type": "segmented", "name": "mode", "variant": "scale", "value": "a", "options": [
                                { "value": "a", "label": "A" }, { "value": "b", "label": "B" }
                            ] }
                        ] }
                    ]
                },
                { "type": "rich", "markdown": "## Notes\n- **Ready**" },
                { "type": "chart", "kind": "donut", "title": "Split", "series": [
                    { "label": "Hours", "points": [["RPG", 12.0], ["Action", 8.0]], "tone": "accent" }
                ] },
                { "type": "diff", "items": [{ "label": "Status", "before": "Backlog", "after": "Playing" }] }
            ]
        }),
        &[],
    )
    .unwrap();
    assert!(matches!(
        page,
        ExtSurface::Page {
            max_width: Some(1280),
            ..
        }
    ));

    for raw in [
        json!({ "kind": "dialog", "title": "Confirm", "width": "narrow", "body": [{ "type": "text", "text": "Proceed?" }], "footer": [{ "type": "button", "label": "Go", "action": "go", "variant": "primary" }] }),
        json!({ "kind": "wizard", "title": "Setup", "currentStep": 0, "steps": [{ "id": "s1", "title": "Step 1", "body": [{ "type": "folderPicker", "name": "dir", "pickId": "roms" }] }] }),
        json!({ "kind": "sheet", "title": "Details", "body": [{ "type": "kv", "items": [{ "label": "SHA", "value": "abc" }] }] }),
        json!({ "kind": "widget", "body": [{ "type": "banner", "text": "Synced", "tone": "success" }], "actions": [{ "type": "button", "label": "Refresh", "icon": "refresh", "action": "refresh" }] }),
        json!({ "kind": "overlay", "dismissible": true, "onDismiss": "done", "body": [{ "type": "empty", "title": "Welcome" }] }),
    ] {
        parse_surface("demo.ext", "s", raw, &[]).unwrap();
    }
}

#[test]
fn rejects_bidi_control_chars_depth_and_unsafe_media() {
    assert!(
        parse_surface(
            "demo",
            "s",
            json!({ "kind": "widget", "body": [{ "type": "text", "text": "ok\u{202e}spoof" }] }),
            &[]
        )
        .is_err()
    );
    assert!(
        parse_surface(
            "demo",
            "s",
            json!({ "kind": "widget", "body": [{ "type": "video", "src": "https://cdn.example.com/a.mp4" }] }),
            &["https://cdn.example.com".into()]
        )
        .is_err()
    );
    assert!(
        parse_surface(
            "demo",
            "s",
            json!({ "kind": "widget", "body": [{ "type": "video", "src": "ext-asset:intro.webm" }] }),
            &[]
        )
        .is_ok()
    );
    assert!(
        parse_surface(
            "demo",
            "s",
            json!({ "kind": "widget", "body": [{ "type": "image", "src": "ext-asset:../secret.png" }] }),
            &[]
        )
        .is_err()
    );
    let mut nested = json!({ "type": "divider" });
    for _ in 0..MAX_SURFACE_DEPTH {
        nested = json!({ "type": "layout", "children": [nested] });
    }
    assert!(
        parse_surface(
            "demo",
            "s",
            json!({ "kind": "widget", "body": [nested] }),
            &[]
        )
        .is_err()
    );
}

#[test]
fn validates_effects_limits_and_gesture_rules() {
    let frame = parse_surface_frame(
        "demo",
        "wizard",
        json!({
            "version": 1,
            "surface": { "kind": "widget", "body": [] },
            "state": { "step": 1 },
            "effects": [
                { "effect": "schedule", "delayMs": 500, "action": "poll" },
                { "effect": "toast", "message": "Saved", "tone": "success" },
                { "effect": "pickFolder", "pickId": "roms", "onResult": "picked" },
                { "effect": "moveDir", "moveId": "m1", "srcHandle": "h1", "srcRel": "a", "destHandle": "h2", "destName": "b", "onDone": "moved" }
            ]
        }),
        &[],
    )
    .unwrap();
    assert!(!frame.effects[0].needs_gesture());
    assert!(!frame.effects[1].needs_gesture());
    assert!(frame.effects[2].needs_gesture());
    assert!(frame.effects[3].needs_gesture());

    assert!(
        validate_effects(&[SurfaceEffect::Schedule {
            delay_ms: 50,
            action: "too_fast".into(),
        }])
        .is_err()
    );
    assert!(
        validate_effects(&[SurfaceEffect::Toast {
            message: "x".repeat(MAX_TOAST_CHARS + 1),
            tone: SurfaceTone::Neutral,
        }])
        .is_err()
    );
}
