use super::*;
fn settings(
    current: Option<Transition>,
    pane: bool,
    dispatch: impl Fn(Option<Transition>, &mut Window, &mut App) + Clone + 'static,
    cx: &App,
) -> Div {
    let v = current.unwrap_or_default();
    let prefix = if pane { "region" } else { "cards" };
    let mut bar = row().child(chip(
        format!("{prefix}-auto"),
        t("ui.media.auto"),
        current.is_none(),
        None,
        dispatch.clone(),
        cx,
    ));
    for (curve, name) in [
        (TransitionCurve::Linear, "addons.scene.linear"),
        (TransitionCurve::Smooth, "addons.scene.smooth"),
        (TransitionCurve::EaseOut, "addons.scene.ease_out"),
        (TransitionCurve::Spring, "addons.scene.spring"),
    ] {
        bar = bar.child(chip(
            format!("{prefix}-{curve:?}"),
            t(name),
            current.is_some() && curve == v.curve,
            Some(Transition { curve, ..v }),
            dispatch.clone(),
            cx,
        ));
    }
    if current.is_none() {
        return bar;
    }
    for (id, label, next) in [
        (
            "duration",
            format!("{} · {} ms", t("addons.scene.duration"), v.duration),
            Transition {
                duration: if v.duration >= 1200 {
                    100
                } else {
                    v.duration + 100
                },
                ..v
            },
        ),
        (
            "delay",
            format!("{} · {} ms", t("addons.scene.delay"), v.delay),
            Transition {
                delay: (v.delay + 50) % 550,
                ..v
            },
        ),
        (
            "intensity",
            format!("{} · {}%", t("addons.scene.scale"), v.intensity),
            Transition {
                intensity: if v.intensity >= 150 {
                    25
                } else {
                    v.intensity + 25
                },
                ..v
            },
        ),
        (
            "repeat",
            format!("↻ × {}", v.repeat),
            Transition {
                repeat: v.repeat % 3 + 1,
                ..v
            },
        ),
    ] {
        bar = bar.child(chip(
            format!("{prefix}-{id}"),
            label,
            false,
            Some(next),
            dispatch.clone(),
            cx,
        ));
    }
    if pane {
        use TransitionAxis as A;
        for (axis, label) in [
            (A::Left, "←".into()),
            (A::Right, "→".into()),
            (A::Up, "↑".into()),
            (A::Down, "↓".into()),
            (A::Fade, t("addons.scene.fade")),
            (A::Zoom, t("addons.scene.scale")),
        ] {
            bar = bar.child(chip(
                format!("motion-{axis:?}"),
                label,
                v.axis == axis,
                Some(Transition { axis, ..v }),
                dispatch.clone(),
                cx,
            ));
        }
    }
    bar
}
pub(super) fn pane(stage: &Stage, k: Pane, send: impl Dispatch, cx: &App) -> Div {
    v_flex()
        .gap_1()
        .child(t("addons.lab.sequence"))
        .child(settings(
            stage.transitions.get(&k).copied(),
            true,
            move |value, w, cx| send(Change::Transition(k, value), w, cx),
            cx,
        ))
}
pub(super) fn cards(
    s: Shelf,
    send: impl Fn(Shelf, &mut Window, &mut App) + Clone + 'static,
    cx: &App,
) -> Div {
    let edit = send.clone();
    v_flex()
        .gap_1()
        .child(t("addons.lab.sequence"))
        .child(settings(
            s.transition,
            false,
            move |transition, w, cx| edit(Shelf { transition, ..s }, w, cx),
            cx,
        ))
        .child(chip(
            "cards-hover",
            t("library.look.hover_outline"),
            s.on_hover,
            Shelf {
                on_hover: !s.on_hover,
                ..s
            },
            send,
            cx,
        ))
}
