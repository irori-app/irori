use std::cell::RefCell;

use irori_extensions::ui_slot::surface::parse_surface_frame;
use serde_json::json;

use super::*;

#[gpui_kit::test]
fn renders_wizard_surface_controls_charts_and_dispatches_events(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::Modifiers;

    cx.update(gpui_kit::component::init);

    let frame = parse_surface_frame(
        "demo.ext",
        "curator",
        json!({
            "version": 1,
            "surface": {
                "kind": "wizard",
                "title": "Curator Wizard",
                "currentStep": 0,
                "steps": [{
                    "id": "s1",
                    "title": "Review changes",
                    "body": [
                        { "type": "number", "id": "limit", "name": "limit", "label": "Max games", "value": 10, "min": 5, "max": 50, "step": 5, "onChange": "set_limit" },
                        { "type": "chart", "kind": "donut", "title": "Genres", "series": [{ "label": "Count", "points": [["RPG", 6.0], ["Action", 4.0]], "tone": "accent" }] },
                        { "type": "diff", "items": [{ "label": "Status", "before": "Backlog", "after": "Playing" }] }
                    ],
                    "footer": [
                        { "type": "button", "id": "apply", "label": "Apply", "variant": "primary", "icon": "check", "action": "apply" }
                    ]
                }]
            }
        }),
        &[],
    )
    .expect("valid wizard frame");

    let events = Rc::new(RefCell::new(Vec::new()));
    let ev_ref = events.clone();
    let (_win, vcx) = cx.add_window_view(|_, _| {
        ExtSurfaceView::new(
            frame,
            HashMap::new(),
            Some(Rc::new(move |ev, _, _| ev_ref.borrow_mut().push(ev))),
        )
    });
    vcx.run_until_parked();

    let inc = vcx
        .debug_bounds("ext:demo.ext:curator:limit-inc")
        .expect("number inc button");
    let apply = vcx
        .debug_bounds("ext:demo.ext:curator:apply")
        .expect("wizard apply button");
    vcx.simulate_click(inc.center(), Modifiers::default());
    vcx.simulate_click(apply.center(), Modifiers::default());
    vcx.run_until_parked();

    assert_eq!(
        *events.borrow(),
        vec![
            ExtSurfaceEvent::Number {
                name: "limit".into(),
                action: Some("set_limit".into()),
                value: 15.0,
            },
            ExtSurfaceEvent::Action {
                action: "apply".into(),
                confirm: None,
            },
        ]
    );
}
