use super::*;
use Material as M;
pub(super) fn controls(stage: &Stage, k: Pane, send: impl Dispatch, cx: &App) -> Div {
    let f = stage.finishes.get(&k).copied().unwrap_or_default();
    let mut presets = row().child(t("addons.finish.material"));
    for (m, text) in [
        (M::Native, "ui.media.auto"),
        (M::Solid, "library.look.panels_solid"),
        (M::Glass, "addons.finish.glass"),
        (M::Frost, "addons.finish.frost"),
        (M::Raised, "addons.finish.raised"),
        (M::Acrylic, "addons.finish.acrylic"),
        (M::Gradient, "addons.widgets.gradient"),
        (M::Metal, "addons.finish.metal"),
        (M::Pixel, "addons.finish.pixel"),
        (M::Custom, "addons.label.custom"),
    ] {
        presets = presets.child(chip(
            format!("finish-{m:?}"),
            t(text),
            m == f.material,
            Change::Finish(k, PaneFinish { material: m, ..f }),
            send.clone(),
            cx,
        ));
    }
    let out = v_flex().gap_2().child(presets);
    if f.material == M::Native {
        return out;
    }
    let mut values = row();
    for (i, (name, v)) in [
        (t("addons.scene.alpha"), f.opacity),
        (t("addons.scene.inset"), f.inset),
        (t("addons.compose.depth"), f.depth),
        ("∠".into(), (f.angle / 15) as u8),
        ("◜".into(), f.corners[0]),
        ("◝".into(), f.corners[1]),
        ("◞".into(), f.corners[2]),
        ("◟".into(), f.corners[3]),
    ]
    .into_iter()
    .enumerate()
    {
        let shown = if i == 3 { f.angle } else { u16::from(v) };
        values = values.child(stepper(
            &format!("finish-{i}"),
            format!("{name} {shown}"),
            |d| {
                let mut n = f;
                let x = v.saturating_add_signed(if i == 0 { d * 5 } else { d });
                match i {
                    0 => n.opacity = x.min(100),
                    1 => n.inset = x.min(8),
                    2 => n.depth = x.min(8),
                    3 => n.angle = (f.angle as i16 + i16::from(d) * 15).rem_euclid(360) as u16,
                    _ => n.corners[i - 4] = x.min(12),
                }
                Change::Finish(k, n)
            },
            send.clone(),
            cx,
        ));
    }
    let toggle = |id: &str, name: &str, field: fn(&mut PaneFinish) -> &mut bool| {
        let mut next = f;
        let value = field(&mut next);
        let on = *value;
        *value = !on;
        chip(
            format!("finish-{id}"),
            t(name),
            on,
            Change::Finish(k, next),
            send.clone(),
            cx,
        )
    };
    out.child(
        values
            .child(toggle("frame", "addons.widgets.frame", |f| &mut f.border))
            .child(toggle("accent", "addons.widgets.accent", |f| &mut f.accent))
            .child(toggle("inner", "addons.studio.ink", |f| &mut f.inner)),
    )
}
