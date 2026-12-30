use super::*;
use controls::*;
use stage::{Metric, Op, Test, Text};
use templates::{Field, Part, Signal};
fn branch(mut col: Div, p: &Part, path: &mut Vec<usize>, d: &Desk, cx: &Context<Sheet>) -> Div {
    if !path.is_empty() {
        let label = match p.kind {
            Field::Cover => t("addons.scene.block.library.edit.slot.cover"),
            Field::Title => t("library.edit.field.title"),
            Field::Badge => t("addons.scene.block.library.year.badges.eyebrow"),
            Field::Developer => t("game.details.developer"),
            Field::Time => t("library.playtime_edit.minutes"),
            Field::Year => t("library.stats.span.year"),
            Field::Star => t("library.bulk.favourite"),
            Field::Progress => t("addons.scene.progress"),
            Field::Status => t("addons.studio.widget"),
            _ => t("addons.scene.layers"),
        };
        let id = path
            .iter()
            .map(|i| (i + 1).to_string())
            .collect::<Vec<_>>()
            .join(".");
        col = col.child(btn(
            format!("part-{id}"),
            format!("{id} · {label}"),
            path == &d.sel.path,
            Command::Path(path.clone()),
            cx,
        ));
    }
    for (i, c) in p.children.iter().enumerate() {
        path.push(i);
        col = branch(col, c, path, d, cx);
        path.pop();
    }
    col
}
fn field_name(f: Text) -> SharedString {
    t(match f {
        Text::Platform => "game.common.platform",
        Text::Publisher => "game.details.publisher",
        Text::Genre => "library.filters.section.genre",
        Text::Minutes => "library.playtime_edit.minutes",
        Text::Year => "library.stats.span.year",
        Text::Title => "library.edit.field.title",
        Text::Developer => "game.details.developer",
        Text::Percent => "addons.scene.progress",
    })
}
pub(super) fn layers(d: &Desk, doc: &Scene, l: &Layout, width: f32, cx: &Context<Sheet>) -> Div {
    let mut out = inspector::section()
        .child(title(t("addons.compose.preview")))
        .child(
            row()
                .child(btn(
                    "simulate-games",
                    t("library.caption.installed"),
                    d.installed,
                    Command::Installed,
                    cx,
                ))
                .child(btn(
                    "simulate-played",
                    t("ui.play_status.played"),
                    d.played,
                    Command::Played,
                    cx,
                ))
                .child(btn("simulate-fav", "★", d.fav, Command::Favourite, cx)),
        );
    let Some(r) =
        model::card_id(doc, l.view).and_then(|key| doc.cards.as_ref()?.definitions.get(key))
    else {
        return out
            .child(muted(cx, t("addons.scene.components")))
            .child(btn(
                "add-cards",
                t("addons.scene.choose"),
                false,
                Command::Presets,
                cx,
            ));
    };
    out = out
        .child(title(format!("{} · {}", t("addons.scene.layers"), r.name)))
        .child(branch(row(), &r.root, &mut vec![], d, cx));
    let Some(p) = model::get_part(&r.root, &d.sel.path) else {
        return out;
    };
    let layer = p.layer.as_deref();
    let mut signals = row();
    for (i, (name, v)) in [
        ("library.caption.installed", Signal::Installed),
        ("ui.play_status.played", Signal::Played),
        ("library.bulk.favourite", Signal::Favourite),
        ("addons.scene.selected", Signal::Selected),
    ]
    .into_iter()
    .enumerate()
    {
        let on = p.when.all.contains(&v);
        let off = p.when.not.contains(&v);
        signals = signals.child(btn(
            format!("test-{i}"),
            format!(
                "{} {}",
                if on {
                    "✓"
                } else if off {
                    "✕"
                } else {
                    "+"
                },
                t(name)
            ),
            on || off,
            Command::Modify(Change::Signal(v)),
            cx,
        ));
    }
    out = out.child(title(t("addons.compose.rules"))).child(signals);
    if matches!(
        p.kind,
        Field::Title | Field::Status | Field::Time | Field::Year | Field::Developer | Field::Store
    ) {
        let mut bindings = row().child(setting(
            "reset-bind",
            t("library.look.reset"),
            false,
            Change::Bind(None),
            cx,
        ));
        for (i, f) in [
            Text::Platform,
            Text::Year,
            Text::Minutes,
            Text::Title,
            Text::Genre,
            Text::Publisher,
            Text::Percent,
            Text::Developer,
        ]
        .into_iter()
        .enumerate()
        {
            bindings = bindings.child(btn(
                format!("bind-{i}"),
                field_name(f),
                layer.and_then(|l| l.bind) == Some(f),
                Command::Modify(Change::Bind(Some(f))),
                cx,
            ));
        }
        out = out.child(title(t("addons.studio.widget"))).child(bindings);
    }
    out = out.child(slider(
        d,
        "opacity",
        t("addons.scene.alpha"),
        Value::Alpha,
        [0., 1., layer.and_then(|l| l.opacity).unwrap_or(1.)],
        width,
        cx,
    ));
    if p.anchor.is_some() {
        out = out.child(slider(
            d,
            "scale",
            t("addons.scene.scale"),
            Value::Scale,
            [0.25, 2., layer.and_then(|l| l.scale).unwrap_or(1.)],
            width,
            cx,
        ));
    }
    comparisons(out, layer, d, width, cx)
}
fn comparisons(
    mut out: Div,
    layer: Option<&stage::Layer>,
    d: &Desk,
    width: f32,
    cx: &Context<Sheet>,
) -> Div {
    for any in [false, true] {
        let tests = layer
            .map(|l| if any { &l.either[..] } else { &l.every[..] })
            .unwrap_or_default();
        let key = if any { "∨" } else { "∧" };
        let mut menu = row().child(title(key));
        for (i, (field, label)) in [
            (Metric::Minutes, "library.playtime_edit.minutes"),
            (Metric::Year, "library.stats.span.year"),
            (Metric::Progress, "addons.scene.progress"),
            (Metric::Width, "settings.pair.width"),
        ]
        .into_iter()
        .enumerate()
        {
            let value = if field == Metric::Year {
                2020.
            } else if field == Metric::Width {
                8.
            } else {
                30.
            };
            menu = menu.child(btn(
                format!("new-{key}-{i}"),
                format!("+ {}", t(label)),
                false,
                Command::Modify(Change::Test(
                    any,
                    None,
                    Some(Test {
                        field,
                        op: Op::Ge,
                        value,
                    }),
                )),
                cx,
            ));
        }
        out = out.child(menu);
        for (i, test) in tests.iter().enumerate() {
            let (name, hi) = match test.field {
                Metric::Minutes => ("library.playtime_edit.minutes", 300.),
                Metric::Year => ("library.stats.span.year", 2100.),
                Metric::Progress => ("addons.scene.progress", 100.),
                Metric::Width => ("settings.pair.width", 60.),
            };
            let mut ops = row();
            for (op, sym) in [
                (Op::Eq, "="),
                (Op::Ne, "≠"),
                (Op::Le, "≤"),
                (Op::Ge, "≥"),
                (Op::Gt, ">"),
                (Op::Lt, "<"),
            ] {
                ops = ops.child(btn(
                    format!("{key}-{i}-{sym}"),
                    sym,
                    test.op == op,
                    Command::Modify(Change::Test(
                        any,
                        Some(i),
                        Some(Test { op, ..test.clone() }),
                    )),
                    cx,
                ));
            }
            ops = ops.child(btn(
                format!("remove-{key}-{i}"),
                "×",
                false,
                Command::Modify(Change::Test(any, Some(i), None)),
                cx,
            ));
            let lo = if test.field == Metric::Year {
                test.value.min(1970.)
            } else {
                0.
            };
            out = out.child(
                v_flex()
                    .id(SharedString::from(format!("threshold-{key}-{i}")))
                    .w_full()
                    .child(ops)
                    .child(slider(
                        d,
                        "threshold",
                        t(name),
                        Value::Threshold(any, i),
                        [lo, test.value.max(hi), test.value],
                        width,
                        cx,
                    )),
            );
        }
    }
    out
}
