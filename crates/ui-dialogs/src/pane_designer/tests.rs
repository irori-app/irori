use super::*;

#[test]
fn pane_canvas_transactions_enforce_bounds_locks_and_history() {
    let mut ed = Designer::default();
    let mut p = Panel::default();
    let cells = Cells::from([(Pane::Collection, [0, 0, 100, 100])]);
    let resize = Change::Transform(Pane::Collection, [0, 0, -20, 0]);
    ed.apply(resize, &mut p, cells.clone());
    let resized = p.clone();
    ed.apply(Change::Undo, &mut p, cells.clone());
    assert!(p.desk.stage.is_none());
    ed.apply(Change::Redo, &mut p, cells.clone());
    assert_eq!(resized, p);
    ed.apply(
        Change::Transform(Pane::Collection, [30, 0, 0, 0]),
        &mut p,
        cells.clone(),
    );
    assert!(ed.rejected);
    ed.apply(Change::Lock(Pane::Collection), &mut p, cells.clone());
    ed.apply(resize, &mut p, cells);
    assert!(ed.rejected);
    assert_eq!(resized, p);
}

#[test]
fn pane_canvas_layers_keep_identity() {
    let mut ed = Designer::default();
    let mut p = Panel::default();
    let cells = Cells::from([
        (Pane::Collection, [0, 0, 80, 100]),
        (Pane::Right, [80, 0, 20, 100]),
    ]);
    ed.apply(Change::Stack, &mut p, cells.clone());
    ed.apply(
        Change::Transform(Pane::Right, [-10, 0, 0, 0]),
        &mut p,
        cells.clone(),
    );
    ed.apply(Change::Front(Pane::Collection), &mut p, cells);
    let stage = p.desk.stage.unwrap();
    assert_eq!(stage.ordered(), [Pane::Right, Pane::Collection]);
    assert_eq!(stage.panes[&Pane::Right][0], 70);
}

#[test]
fn pane_canvas_finish_is_portable_bounded_and_reversible() {
    let mut ed = Designer::default();
    let mut p = Panel::default();
    let cells = Cells::from([(Pane::Collection, [0, 0, 100, 100])]);
    let mut f = PaneFinish {
        material: Material::Raised,
        ..Default::default()
    };
    ed.apply(Change::Finish(Pane::Collection, f), &mut p, cells.clone());
    let saved = serde_json::to_string(&p).unwrap();
    assert_eq!(serde_json::from_str::<Panel>(&saved).unwrap(), p);
    f.opacity = 101;
    ed.apply(Change::Finish(Pane::Collection, f), &mut p, cells.clone());
    assert!(ed.rejected);
    ed.apply(Change::Undo, &mut p, cells);
    assert!(p.desk.stage.is_none());
}

#[test]
fn pane_canvas_motion_curves_end_at_rest_and_invalid_timings_are_rejected() {
    for curve in [
        TransitionCurve::Smooth,
        TransitionCurve::Linear,
        TransitionCurve::EaseOut,
        TransitionCurve::Spring,
    ] {
        let v = Transition {
            curve,
            repeat: 3,
            ..Default::default()
        };
        assert_eq!(v.progress(0.), 0.);
        assert_eq!(v.progress(1.), 1.);
        let mut p = Panel::default();
        p.desk.shelf.transition = Some(v);
        assert!(p.valid());
        p.desk.shelf.transition = Some(Transition { duration: 0, ..v });
        assert!(!p.valid());
    }
}
