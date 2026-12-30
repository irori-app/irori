use super::*;
use controls::*;
use drag::{Handle, handle};

pub(super) fn section() -> Div {
    v_flex().w_full().min_w_0().gap_2()
}
pub(super) fn panel(d: &Desk, doc: &Scene, l: &Layout, width: f32, cx: &Context<Sheet>) -> Div {
    let mut pane = section();
    match d.tool {
        Tool::Orbit | Tool::Timing => {
            if let Some(o) = &l.orbit {
                if d.tool == Tool::Orbit {
                    return orbit(d, o, width, cx);
                }
                return timing(d, o, width, cx);
            }
        }
        Tool::Layers => return layers::layers(d, doc, l, width, cx),
        Tool::Scope => return scope(d, doc, cx),
        _ => {}
    }
    let nodes = model::nodes(doc);
    let sel = nodes
        .iter()
        .find(|(id, _)| id == &d.sel.node)
        .and_then(|(_, r)| *r);
    let name = |r: Option<Region>| {
        r.map(region_title)
            .unwrap_or_else(|| t("library.look.tab.cards"))
    };
    let advanced = d.tool == Tool::Arrange;
    let selected = l.areas.get(&d.sel.node);
    let mut choices = row();
    for (i, (key, r)) in nodes.iter().enumerate() {
        choices = choices.child(btn(
            format!("select-{i}"),
            name(*r),
            key == &d.sel.node,
            Command::Node(key.clone()),
            cx,
        ));
    }
    if advanced {
        pane = pane.child(title(t("addons.scene.layers"))).child(choices);
    }
    if sel.is_none() || !advanced {
        let mut modes = row();
        for (view, key) in [
            (View::Grid, "library.toolbar.grid"),
            (View::List, "library.toolbar.list"),
        ] {
            let mut tile = v_flex().w_full().gap_1();
            for _ in 0..2 {
                let mut wire = h_flex().w_full().gap_1();
                for _ in 0..if view == View::Grid { 3 } else { 1 } {
                    wire = wire.child(
                        div()
                            .flex_1()
                            .rounded_sm()
                            .bg(cx.theme().primary.opacity(0.6))
                            .h(rems(0.42)),
                    );
                }
                tile = tile.child(wire);
            }
            modes = modes.child(
                setting(key, t(key), l.view == Some(view), Change::View(view), cx)
                    .flex_col()
                    .gap_2()
                    .py_2()
                    .flex_1()
                    .child(tile),
            );
        }
        pane = pane.child(title(t("library.look.tab.layout"))).child(modes);
    }
    if let Some(r) = sel.filter(|_| advanced) {
        if r.shelf() {
            let enabled = l.orbit.as_ref().is_some_and(|o| o.node == d.sel.node);
            pane = pane.child(setting(
                "toggle-orbit",
                t("addons.compose.orbit"),
                enabled,
                Change::Orbit(!enabled),
                cx,
            ));
        }
        pane = pane.child(setting(
            "delete-area",
            format!("− {}", name(sel)).into(),
            false,
            Change::Delete,
            cx,
        ));
    }
    if let Some(&[x, y, w, h]) = selected
        && advanced
    {
        pane = position_controls(pane, d, [x, y, w, h], cx);
    }
    if l.areas.len() > 1 {
        pane = pane.child(
            row()
                .child(setting(
                    "mirror-x",
                    "◧ ⇄ ◨".into(),
                    false,
                    Change::Mirror(false),
                    cx,
                ))
                .child(setting(
                    "mirror-y",
                    "⬒ ⇅ ⬓".into(),
                    false,
                    Change::Mirror(true),
                    cx,
                )),
        );
    }
    if l.areas.is_empty() {
        return pane.child(setting(
            "map-canvas",
            t("addons.scene.canvas"),
            true,
            Change::Fill,
            cx,
        ));
    }
    if !advanced && l.orbit.is_some() {
        pane = pane.child(title(t("addons.compose.orbit"))).child(
            row()
                .child(setting(
                    "prism-focus",
                    "◁ ▣ ▷".into(),
                    false,
                    Change::Shape(0),
                    cx,
                ))
                .child(setting(
                    "prism-fan",
                    "◥ ▬ ◤".into(),
                    false,
                    Change::Shape(1),
                    cx,
                ))
                .child(setting(
                    "prism-line",
                    "▥ ▥ ▥".into(),
                    false,
                    Change::Shape(2),
                    cx,
                )),
        );
    }
    let mut gallery = row();
    for (i, r) in [
        Region::Feature,
        Region::Favourites,
        Region::Recent,
        Region::Installed,
        Region::Details,
        Region::Space,
    ]
    .into_iter()
    .enumerate()
    {
        if r != Region::Space && nodes.iter().any(|(_, a)| *a == Some(r)) {
            continue;
        }
        let tile = btn(
            format!("insert-{i}"),
            format!("+ {}", region_title(r)),
            false,
            Command::Modify(Change::Add(r, d.sel.node.clone())),
            cx,
        )
        .flex_col()
        .w(rems((width - 0.4) / 2.))
        .py_1()
        .gap_1()
        .child(if r == Region::Space {
            div()
                .h(rems(2.5))
                .w_full()
                .rounded_md()
                .border_1()
                .border_color(cx.theme().border)
        } else {
            canvas::art(2.5, i, true)
        });
        gallery = gallery.child(handle(tile, Handle::Region(r), d, cx));
    }
    pane.child(title(t("addons.scene.components")))
        .child(gallery)
}
fn scope(d: &Desk, doc: &Scene, cx: &Context<Sheet>) -> Div {
    let mut choices = row();
    for (i, k) in [
        "game.common.platform",
        "library.smart.rule.category",
        "library.smart.quick.category",
    ]
    .into_iter()
    .enumerate()
    {
        choices = choices.child(btn(
            format!("scope-{i}"),
            t(k),
            i == d.filter,
            Command::Filter(i),
            cx,
        ));
    }
    let mut presets = row();
    for (i, name) in ["favourites", "linux", "windows", "Arcade"]
        .into_iter()
        .enumerate()
    {
        let mut scope = stage::Scope::default();
        match i {
            0 => scope.collection = Some(name.into()),
            3 => scope.category = Some(name.into()),
            _ => scope.platform = Some(name.into()),
        }
        if doc
            .cards
            .as_ref()
            .is_some_and(|b| b.layouts.iter().any(|l| l.when == scope))
        {
            continue;
        }
        presets = presets.child(btn(
            format!("context-{i}"),
            format!("+ {}", scope_label(&scope)),
            false,
            Command::Modify(Change::Rule(scope)),
            cx,
        ));
    }
    let count = doc.cards.as_ref().map_or(0, |b| b.layouts.len());
    let mut actions = row();
    if d.sel.index > 0 {
        actions = actions.child(setting(
            "earlier",
            "↑".into(),
            false,
            Change::Priority(-1),
            cx,
        ));
    }
    if d.sel.index + 1 < count {
        actions = actions.child(setting("later", "↓".into(), false, Change::Priority(1), cx));
    }
    if count > 1 {
        actions = actions.child(setting(
            "delete-rule",
            t("library.categories.delete"),
            false,
            Change::DeleteRule,
            cx,
        ));
    }
    section()
        .child(title(t("addons.compose.context")))
        .child(rules(doc, d, cx))
        .child(actions)
        .child(title(t("addons.compose.add_context")))
        .child(presets)
        .child(choices)
        .child(Input::new(&d.input))
        .child(btn(
            "add-rule",
            t("addons.compose.add_context"),
            true,
            Command::Create,
            cx,
        ))
}
fn orbit(d: &Desk, o: &Orbit, width: f32, cx: &Context<Sheet>) -> Div {
    let key = orbit_key(o, &d.sel);
    let Some(p) = o.states.get(key) else {
        return div();
    };
    let mut states = row();
    for (i, k) in o.states.keys().enumerate() {
        states = states.child(btn(
            format!("pose-{i}"),
            k.clone(),
            k == key,
            Command::Pose(k.clone()),
            cx,
        ));
    }
    if o.states.len() < 6 {
        states = states.child(setting("add-pose", "+".into(), false, Change::State, cx));
    }
    let mut visible = row();
    for n in [3, 5, 7, 9] {
        visible = visible.child(btn(
            format!("visible-{n}"),
            n.to_string(),
            p.visible == n,
            Command::Modify(Change::Visible(n)),
            cx,
        ));
    }
    let mut points = row();
    for i in 0..4 {
        points = points.child(btn(
            format!("depth-{i}"),
            (i + 1).to_string(),
            d.point == i,
            Command::Point(i),
            cx,
        ));
    }
    let mut out = section()
        .child(title(t("addons.compose.orbit")))
        .child(states)
        .child(setting(
            "initial",
            t("addons.studio.start"),
            o.initial == key,
            Change::Initial,
            cx,
        ))
        .child(title(t("addons.compose.path")))
        .child(points)
        .child(slider(
            d,
            "depth",
            t("addons.compose.depth"),
            Value::Depth(d.point),
            [0., 3., p.path.get(d.point).map_or(0., |p| p[2])],
            width,
            cx,
        ))
        .child(visible);
    for (id, label, field, v) in [
        ("turn", "↶ Y".into(), Value::Turn, [-65., 65., p.turn]),
        ("roll", "↻ Z".into(), Value::Roll, [-45., 45., p.roll]),
        (
            "cover-width",
            t("settings.pair.width"),
            Value::Width,
            [0.08, 0.75, p.width],
        ),
        (
            "cover-height",
            t("addons.studio.height"),
            Value::Height,
            [0.1, 1., p.height],
        ),
    ] {
        out = out.child(slider(d, id, label, field, v, width, cx));
    }
    for (i, (e, name)) in [
        (stage::Event::Toggle, "◫"),
        (stage::Event::Previous, "‹"),
        (stage::Event::Next, "›"),
    ]
    .into_iter()
    .enumerate()
    {
        let mut line = row().child(title(name)).child(btn(
            format!("stay-{i}"),
            "–",
            !p.on.contains_key(&e),
            Command::Modify(Change::Link(e, None)),
            cx,
        ));
        for (j, k) in o.states.keys().enumerate() {
            line = line.child(btn(
                format!("go-{i}-{j}"),
                k.clone(),
                p.on.get(&e) == Some(k),
                Command::Modify(Change::Link(e, Some(k.clone()))),
                cx,
            ));
        }
        out = out.child(line);
    }
    out
}
fn timing(d: &Desk, o: &Orbit, width: f32, cx: &Context<Sheet>) -> Div {
    let mut steps = row();
    let mut rail = h_flex().gap_1().w_full();
    for (i, s) in o.steps.iter().enumerate() {
        steps = steps.child(btn(
            format!("step-{i}"),
            (i + 1).to_string(),
            i == d.sel.step,
            Command::Step(i),
            cx,
        ));
        rail = rail.child(
            btn(
                format!("clip-{i}"),
                format!("{} ms", s.ms),
                i == d.sel.step,
                Command::Step(i),
                cx,
            )
            .w(relative(s.ms as f32 / o.duration().max(1) as f32 * 0.92)),
        );
    }
    if o.steps.len() < 6 && o.duration() <= 584 {
        steps = steps.child(setting("add-step", "+".into(), false, Change::AddStep, cx));
    }
    if !o.steps.is_empty() {
        steps = steps.child(setting(
            "remove-step",
            "−".into(),
            false,
            Change::RemoveStep,
            cx,
        ));
    }
    let mut out = section()
        .child(title(format!(
            "{} · {} ms",
            t("addons.compose.timeline"),
            o.duration()
        )))
        .child(rail)
        .child(title(t("addons.compose.frame")))
        .child(steps)
        .child(btn(
            "play-step",
            format!("▶ {}", t("addons.scene.replay")),
            true,
            Command::Move(1),
            cx,
        ));
    let Some(s) = o.steps.get(d.sel.step) else {
        return out;
    };
    let [a, b, c, e] = s.bezier;
    let graph = board::curve(
        [[0., 1.], [a, 1. - b], [c, 1. - e], [1., 0.]],
        (width, 7.),
        false,
        d,
        cx,
    )
    .rounded_md()
    .bg(cx.theme().foreground.opacity(0.06));
    out = out
        .child(graph)
        .child(
            row()
                .child(setting(
                    "linear",
                    t("addons.scene.linear"),
                    false,
                    Change::Curve([0., 0., 1., 1.]),
                    cx,
                ))
                .child(setting(
                    "ease-out",
                    t("addons.scene.ease_out"),
                    false,
                    Change::Curve([0., 0., 0.58, 1.]),
                    cx,
                )),
        )
        .child(slider(
            d,
            "duration",
            t("addons.compose.tempo"),
            Value::Duration,
            [
                16.,
                (600 - o.duration()) as f32 + f32::from(s.ms),
                f32::from(s.ms),
            ],
            width,
            cx,
        ));
    if d.sel.step + 1 < o.steps.len() {
        out = out.child(slider(
            d,
            "end",
            t("addons.scene.progress"),
            Value::End,
            [0., 1.25, s.to],
            width,
            cx,
        ));
    }
    out
}

fn position_controls(mut pane: Div, d: &Desk, [x, y, w, h]: [f32; 4], cx: &Context<Sheet>) -> Div {
    let mut position = row();
    for (label, delta) in [
        ("←", [-0.02, 0.]),
        ("↑", [0., -0.02]),
        ("↓", [0., 0.02]),
        ("→", [0.02, 0.]),
    ] {
        position = position.child(setting(
            label,
            label.into(),
            false,
            Change::Point(PointKind::Move, delta),
            cx,
        ));
    }
    let mut resize = row();
    for (label, delta) in [
        ("↔ −", [-0.02, 0.]),
        ("↔ +", [0.02, 0.]),
        ("↕ −", [0., -0.02]),
        ("↕ +", [0., 0.02]),
    ] {
        resize = resize.child(setting(
            label,
            label.into(),
            false,
            Change::Point(PointKind::Size, delta),
            cx,
        ));
    }
    pane = pane
        .child(btn(
            "snap",
            t("addons.compose.snap"),
            d.sel.snap,
            Command::Snap,
            cx,
        ))
        .child(title(format!(
            "{}   {:.0}% · {:.0}%",
            t("addons.compose.position"),
            x * 100.,
            y * 100.
        )))
        .child(position)
        .child(title(format!(
            "{}   {:.0}% × {:.0}%",
            t("addons.compose.size"),
            w * 100.,
            h * 100.
        )))
        .child(resize)
        .child(muted(
            cx,
            format!(
                "← {:.0}%   ↑ {:.0}%   → {:.0}%   ↓ {:.0}%",
                x * 100.,
                y * 100.,
                (1. - x - w).max(0.) * 100.,
                (1. - y - h).max(0.) * 100.
            ),
        ));
    pane
}
