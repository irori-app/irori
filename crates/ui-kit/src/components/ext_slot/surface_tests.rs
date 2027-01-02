use std::cell::RefCell;

use super::*;

#[gpui_kit::test]
fn renders_wizard_surface_controls_charts_and_dispatches_events(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::{Context, IntoElement, Modifiers, Render};

    cx.update(gpui_kit::component::init);

    struct Harness {
        spec: ExtSurfaceSpec,
        events: Rc<RefCell<Vec<ExtSurfaceEvent>>>,
    }

    impl Render for Harness {
        fn render(&mut self, _w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let events = self.events.clone();
            let rctx = ExtSurfaceRenderCtx {
                on_event: Some(Rc::new(move |ev, _, _| {
                    events.borrow_mut().push(ev);
                })),
                ..Default::default()
            };
            div()
                .size_full()
                .child(render_ext_surface(&self.spec, &rctx, cx))
        }
    }

    let events = Rc::new(RefCell::new(Vec::new()));
    let spec = ExtSurfaceSpec::Wizard {
        title: "Curator Wizard".into(),
        step_index: 0,
        step_count: 2,
        step_title: "Review changes".into(),
        body: vec![
            ExtSurfaceNode::Number {
                id: "num-limit".into(),
                name: "limit".into(),
                label: Some("Max games".into()),
                value: 10.0,
                min: Some(5.0),
                max: Some(50.0),
                step: 5.0,
                disabled: false,
                on_change: Some("set_limit".into()),
            },
            ExtSurfaceNode::Chart {
                kind: SurfaceChartKind::Donut,
                title: Some("Genres".into()),
                series: vec![SurfaceChartSeries {
                    label: "Count".into(),
                    points: vec![("RPG".into(), 6.0), ("Action".into(), 4.0)],
                    tone: PillTone::Primary,
                }],
            },
            ExtSurfaceNode::Diff {
                items: vec![("Status".into(), "Backlog".into(), "Playing".into())],
            },
        ],
        footer: vec![ExtSurfaceNode::Button {
            id: "wizard-apply".into(),
            label: "Apply".into(),
            variant: CapsuleBtnVariant::Primary,
            icon: Some("check".into()),
            disabled: false,
            action: "apply".into(),
            confirm: None,
        }],
    };

    let ev_ref = events.clone();
    let (_win, vcx) = cx.add_window_view(|_, _| Harness {
        spec,
        events: ev_ref,
    });
    vcx.run_until_parked();

    let inc = vcx
        .debug_bounds("num-limit-inc")
        .expect("number inc button");
    let apply = vcx
        .debug_bounds("wizard-apply")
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
