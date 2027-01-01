//! Headless Desktop board & Orbit composer mutations.
//! Author a copy, validate the complete scene, and publish it as one history entry.
use std::collections::BTreeMap;
use std::sync::Arc;

use anyhow::{Context as _, Result, ensure};
use irori_pack_scenes::scenes::{
    Deck, Edit, Kind, Region, Scene,
    templates::{
        Part, Signal, Slot, Templates,
        stage::{self, Layout, Orbit, Pose, View},
    },
};

pub const LIB: &str = "desktop.library";

#[derive(Clone, Default, Debug, PartialEq)]
pub struct Selection {
    pub index: usize,
    pub node: String,
    pub pose: String,
    pub step: usize,
    pub path: Vec<usize>,
    pub snap: bool,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum PointKind {
    Move,
    Size,
    Path(usize),
    Ease(usize),
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Value {
    Turn,
    Roll,
    Width,
    Height,
    Depth(usize),
    Duration,
    End,
    Alpha,
    Scale,
    Threshold(bool, usize),
}

#[derive(Clone, Debug)]
pub enum Change {
    Start(bool),
    Convert,
    View(View),
    Add(Region, String),
    Delete,
    Orbit(bool),
    Swap(String),
    Mirror(bool),
    Fill,
    Rule(stage::Scope),
    DeleteRule,
    Priority(i32),
    Initial,
    State,
    Link(stage::Event, Option<String>),
    Visible(u8),
    Shape(usize),
    Set(Value, f32),
    Point(PointKind, [f32; 2]),
    AddStep,
    RemoveStep,
    Curve([f32; 4]),
    Signal(Signal),
    Bind(Option<stage::Text>),
    Test(bool, Option<usize>, Option<stage::Test>),
}

pub(super) fn prisma() -> Result<Scene> {
    Ok(serde_json::from_str(include_str!(
        "../../../examples/prisma-library.json"
    ))?)
}

pub fn book(doc: &mut Scene) -> &mut Templates {
    Arc::make_mut(doc.cards.get_or_insert_with(Default::default))
}

pub fn card_id(doc: &Scene, view: Option<View>) -> Option<&str> {
    let b = doc.cards.as_ref()?;
    let slot = if view == Some(View::List) {
        Slot::List
    } else {
        Slot::Grid
    };
    Some(&b.bindings.get(&slot)?.use_id)
}

fn part<'a>(p: &'a mut Part, path: &[usize]) -> Option<&'a mut Part> {
    if let Some((i, rest)) = path.split_first() {
        part(p.children.get_mut(*i)?, rest)
    } else {
        Some(p)
    }
}

pub fn get_part<'a>(mut p: &'a Part, path: &[usize]) -> Option<&'a Part> {
    for i in path {
        p = p.children.get(*i)?;
    }
    Some(p)
}

pub fn nodes(doc: &Scene) -> Vec<(String, Option<Region>)> {
    let mut ret = Vec::new();
    if let Some(c) = &doc.composition {
        c.root.visit(&mut |n, _| {
            if matches!(n.kind, Kind::Cards | Kind::Widget) {
                ret.push((n.id.clone(), n.style.region));
            }
        });
    }
    ret
}

fn base(doc: &Scene) -> Result<Layout> {
    let list = nodes(doc);
    ensure!(!list.is_empty(), "empty library");
    let height = 1. / list.len() as f32;
    let mut areas = BTreeMap::new();
    for (i, (id, _)) in list.into_iter().enumerate() {
        areas.insert(id, [0., height * i as f32, 1., height]);
    }
    let view = doc
        .composition
        .as_ref()
        .and_then(|c| c.root.first_of_kind(Kind::Cards))
        .and_then(|n| n.style.deck)
        .map(|v| {
            if v == Deck::List {
                View::List
            } else {
                View::Grid
            }
        });
    Ok(Layout {
        areas,
        when: Default::default(),
        view,
        orbit: None,
    })
}

pub fn stage(doc: &Scene, index: usize) -> Option<&Layout> {
    doc.cards.as_ref()?.layouts.get(index)
}

fn active(doc: &mut Scene, index: usize) -> Result<&mut Layout> {
    book(doc).layouts.get_mut(index).context("missing layout")
}

fn template_orbit() -> Result<Orbit> {
    book(&mut prisma()?)
        .layouts
        .pop()
        .and_then(|l| l.orbit)
        .context("missing orbit")
}

fn template(clear: bool) -> Result<Scene> {
    let mut next = prisma()?;
    if clear {
        let root = &mut next.composition.as_mut().context("missing root")?.root;
        root.children.retain(|n| n.kind != Kind::Widget);
        let layout = base(&next)?;
        book(&mut next).layouts = vec![layout];
    }
    Ok(next)
}

fn convert(doc: &mut Scene) -> Result<()> {
    let root = &mut doc.composition.as_mut().context("missing document")?.root;
    if !root.board_enabled() {
        let id = root
            .first_of_kind(Kind::Cards)
            .context("missing cards")?
            .id
            .clone();
        root.find_mut(&id).context("missing cards")?.style.deck = Some(Deck::Grid);
    }
    let layout = base(doc)?;
    book(doc).layouts.push(layout);
    Ok(())
}

fn insert(doc: &mut Scene, sel: &Selection, r: Region, target: &str) -> Result<String> {
    let mut layers = std::mem::take(&mut book(doc).layouts);
    let card = nodes(doc)
        .into_iter()
        .find(|(_, r)| r.is_none())
        .context("missing collection")?
        .0;
    let (mut next, id) = doc.edited(LIB, &card, Edit::AddRegion(r))?;
    for (i, l) in layers.iter_mut().enumerate() {
        if l.areas.is_empty() {
            continue;
        }
        let key = if l.areas.contains_key(target) {
            target
        } else {
            &card
        };
        let a = l.areas.get_mut(key).context("missing region")?;
        let [x, y, w, h] = *a;
        let rect = if w >= h && w >= 0.55 && key != card {
            *a = [x, y, w * 0.42 - 0.01, h];
            [x + w * 0.42 + 0.01, y, w * 0.58 - 0.01, h]
        } else {
            *a = [x, y + h * 0.42 + 0.01, w, h * 0.58 - 0.01];
            [x, y, w, h * 0.42 - 0.01]
        };
        ensure!(
            rect[2] > 0.04 && rect[3] > 0.04 && a[2] > 0.04 && a[3] > 0.04,
            "insufficient space"
        );
        l.areas.insert(id.clone(), rect);
        if r.shelf() && l.orbit.is_none() && i == sel.index {
            l.orbit = Some(Orbit {
                node: id.clone(),
                ..template_orbit()?
            });
        }
    }
    book(&mut next).layouts = layers;
    *doc = next;
    Ok(id)
}

fn remove(doc: &mut Scene, id: &str) -> Result<()> {
    let mut layers = std::mem::take(&mut book(doc).layouts);
    let (mut next, _) = doc.edited(LIB, id, Edit::Remove)?;
    for l in &mut layers {
        if let Some([x, y, w, h]) = l.areas.remove(id) {
            for a in l.areas.values_mut() {
                let [u, v, s, t] = *a;
                if close(u, x) && close(w, s) && (adj(y + h, v) || adj(v + t, y)) {
                    *a = [u, y.min(v), s, (v + t).max(y + h) - y.min(v)];
                    break;
                }
                if close(y, v) && close(h, t) && (adj(x + w, u) || adj(u + s, x)) {
                    *a = [x.min(u), y, (x + w).max(u + s) - x.min(u), t];
                    break;
                }
            }
        }
        if l.orbit.as_ref().is_some_and(|o| o.node == id) {
            l.orbit = None;
        }
    }
    book(&mut next).layouts = layers;
    *doc = next;
    Ok(())
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.0001
}

fn adj(a: f32, b: f32) -> bool {
    (a - b).abs() <= 0.025
}

pub fn orbit_key<'a>(o: &'a Orbit, s: &'a Selection) -> &'a str {
    if o.states.contains_key(&s.pose) {
        &s.pose
    } else {
        &o.initial
    }
}

fn orbit_change(o: &mut Orbit, s: &mut Selection, c: Change) -> Result<()> {
    let key = orbit_key(o, s).to_owned();
    let pose = o.states.get_mut(&key).context("missing state")?;
    match c {
        Change::Initial => o.initial = key,
        Change::State => {
            let name = (1..=7)
                .map(|i| format!("pose{i}"))
                .find(|k| !o.states.contains_key(k))
                .context("state limit")?;
            let p = o.states.get_mut(&key).context("missing state")?;
            let mut copy = p.clone();
            p.on.insert(stage::Event::Toggle, name.clone());
            copy.on.insert(stage::Event::Toggle, key);
            s.pose = name.clone();
            o.states.insert(name, copy);
        }
        Change::Link(e, next) => {
            if let Some(next) = next {
                pose.on.insert(e, next);
            } else {
                pose.on.remove(&e);
            }
        }
        Change::Visible(n) => pose.visible = n,
        Change::Shape(i) => {
            let source = template_orbit()?;
            let p = source
                .states
                .get(if i == 1 { "fan" } else { "focus" })
                .context("missing preset")?;
            if i == 2 {
                pose.path = [
                    [0.1, 0.5, 0.],
                    [0.35, 0.5, 0.],
                    [0.65, 0.5, 0.],
                    [0.9, 0.5, 0.],
                ];
                pose.roll = 0.;
                pose.turn = 0.;
                pose.width = 0.18;
            } else {
                *pose = Pose {
                    on: pose.on.clone(),
                    ..p.clone()
                };
            }
        }
        Change::Point(PointKind::Path(i), [x, y]) => {
            let p = pose.path.get_mut(i).context("missing point")?;
            p[0] = x;
            p[1] = y;
        }
        Change::Set(Value::Turn, v) => pose.turn = v,
        Change::Set(Value::Roll, v) => pose.roll = v,
        Change::Set(Value::Width, v) => pose.width = v,
        Change::Set(Value::Height, v) => pose.height = v,
        Change::Set(Value::Depth(i), v) => pose.path.get_mut(i).context("point")?[2] = v,
        Change::AddStep => {
            let ms = (600_u32.saturating_sub(o.duration())).min(120);
            ensure!(ms >= 16, "duration limit");
            s.step = o.steps.len();
            o.steps.push(stage::Step {
                ms: ms as u16,
                to: 1.,
                bezier: [0.25, 0.1, 0.25, 1.],
            });
        }
        Change::RemoveStep => {
            ensure!(s.step < o.steps.len(), "missing step");
            o.steps.remove(s.step);
            s.step = s.step.saturating_sub(1);
            if let Some(last) = o.steps.last_mut() {
                last.to = 1.;
            }
        }
        _ => {
            let step = o.steps.get_mut(s.step).context("missing step")?;
            match c {
                Change::Point(PointKind::Ease(i), [x, y]) if i < 2 => {
                    if let Some(bx) = step.bezier.get_mut(i * 2) {
                        *bx = x;
                    }
                    if let Some(by) = step.bezier.get_mut(i * 2 + 1) {
                        *by = 1. - y;
                    }
                }
                Change::Set(Value::Duration, v) => step.ms = v.round() as u16,
                Change::Set(Value::End, v) => step.to = v,
                Change::Curve(b) => step.bezier = b,
                _ => anyhow::bail!("invalid step"),
            }
        }
    }
    Ok(())
}

fn conditions(doc: &mut Scene, s: &Selection, c: Change) -> Result<()> {
    let id = card_id(doc, stage(doc, s.index).and_then(|l| l.view))
        .context("missing card")?
        .to_string();
    let r = Arc::make_mut(
        book(doc)
            .definitions
            .get_mut(&id)
            .context("missing recipe")?,
    );
    let p = part(&mut r.root, &s.path).context("missing layer")?;
    if let Change::Signal(v) = c {
        if p.when.all.contains(&v) {
            p.when.all.retain(|a| *a != v);
            p.when.not.push(v);
        } else if p.when.not.contains(&v) {
            p.when.not.retain(|a| *a != v);
        } else {
            p.when.all.push(v);
        }
        return Ok(());
    }
    let l = p.layer.get_or_insert_with(Default::default);
    match c {
        Change::Bind(v) => l.bind = v,
        Change::Set(Value::Alpha, v) => l.opacity = Some(v),
        Change::Set(Value::Scale, v) => l.scale = Some(v),
        Change::Set(Value::Threshold(any, i), v) => {
            let a = if any { &mut l.either } else { &mut l.every };
            a.get_mut(i).context("missing test")?.value = v;
        }
        Change::Test(any, i, test) => {
            let a = if any { &mut l.either } else { &mut l.every };
            match (i, test) {
                (None, Some(t)) => a.push(t),
                (Some(i), Some(t)) => *a.get_mut(i).context("missing test")? = t,
                (Some(i), None) if i < a.len() => {
                    a.remove(i);
                }
                _ => anyhow::bail!("invalid test"),
            }
        }
        _ => anyhow::bail!("invalid condition"),
    }
    Ok(())
}

/// Normalized magnetic guides. Reject intersections in the scene validator.
pub fn adjust(
    layout: &Layout,
    node: &str,
    kind: PointKind,
    [dx, dy]: [f32; 2],
    snap: bool,
) -> Option<[f32; 4]> {
    let [x, y, w, h] = *layout.areas.get(node)?;
    let axis = |start: f32, len: f32, d: f32, horizontal: bool| {
        let resize = kind == PointKind::Size;
        let (lo, hi) = if resize {
            ((start + 0.06).min(1.), 1.)
        } else {
            (0., (1. - len).max(0.))
        };
        let raw = (start + if resize { len } else { 0. } + d).clamp(lo, hi);
        let mut best = raw;
        let mut near = 0.012;
        let mut consider = |v: f32| {
            let dist = (raw - v).abs();
            if snap && dist < near && (lo..=hi).contains(&v) {
                best = v;
                near = dist;
            }
        };
        let mut align = |p: f32| {
            consider(p);
            if !resize {
                consider(p - len);
                consider(p - len * 0.5);
            }
        };
        for p in [0., 0.25, 0.5, 0.75, 1.] {
            align(p);
        }
        for (key, &[a, b, c, d]) in &layout.areas {
            if key == node {
                continue;
            }
            let (v, l) = if horizontal { (a, c) } else { (b, d) };
            for p in [v, v + l * 0.5, v + l] {
                align(p);
            }
        }
        if resize {
            (start, best - start)
        } else {
            (best, len)
        }
    };
    let (x, w) = axis(x, w, dx, true);
    let (y, h) = axis(y, h, dy, false);
    Some([x, y, w, h])
}

pub fn edit(scene: Option<&Scene>, s: &mut Selection, c: Change) -> Result<Scene> {
    let mut doc = scene.cloned().unwrap_or_default();
    let idx = s.index;
    match c {
        Change::Start(clear) => {
            let widgets = doc.widgets.take();
            doc = template(clear)?;
            doc.widgets = widgets;
            *s = Selection::default();
            s.index = book(&mut doc).layouts.len().saturating_sub(1);
            s.node = "cards".into();
        }
        Change::Convert => {
            convert(&mut doc)?;
            s.index = 0;
        }
        Change::Add(r, ref target) => {
            s.node = insert(&mut doc, s, r, target)?;
            s.pose.clear();
        }
        Change::Delete => {
            remove(&mut doc, &s.node)?;
            s.node.clear();
        }
        Change::Rule(scope) => {
            let mut next = active(&mut doc, idx)?.clone();
            ensure!(
                !book(&mut doc).layouts.iter().any(|l| l.when == scope),
                "duplicate scope"
            );
            next.when = scope;
            book(&mut doc).layouts.insert(0, next);
            s.index = 0;
        }
        Change::DeleteRule => {
            let a = &mut book(&mut doc).layouts;
            ensure!(idx < a.len() && a.len() > 1, "missing rule");
            a.remove(idx);
            s.index = idx.saturating_sub(1);
        }
        Change::Priority(delta) => {
            let a = &mut book(&mut doc).layouts;
            let j = idx.saturating_add_signed(delta as isize);
            ensure!(idx < a.len() && j < a.len(), "invalid priority");
            a.swap(idx, j);
            s.index = j;
        }
        Change::View(v) => {
            active(&mut doc, idx)?.view = Some(v);
            s.path.clear();
        }
        Change::Fill => {
            let layout = base(&doc)?;
            active(&mut doc, idx)?.areas = layout.areas;
        }
        Change::Mirror(vertical) => {
            for [x, y, w, h] in active(&mut doc, idx)?.areas.values_mut() {
                if vertical {
                    *y = (1. - *h - *y).max(0.);
                } else {
                    *x = (1. - *w - *x).max(0.);
                }
            }
        }
        Change::Swap(ref target) => {
            let a = &mut active(&mut doc, idx)?.areas;
            let old = *a.get(&s.node).context("missing selection")?;
            let new = *a.get(target).context("missing target")?;
            a.insert(s.node.clone(), new);
            a.insert(target.clone(), old);
        }
        Change::Orbit(on) => {
            let l = active(&mut doc, idx)?;
            l.orbit = if on {
                Some(Orbit {
                    node: s.node.clone(),
                    ..l.orbit.take().unwrap_or(template_orbit()?)
                })
            } else {
                None
            };
            s.pose.clear();
        }
        Change::Point(kind @ (PointKind::Move | PointKind::Size), delta) => {
            let l = active(&mut doc, idx)?;
            let rect = adjust(l, &s.node, kind, delta, s.snap).context("missing region")?;
            l.areas.insert(s.node.clone(), rect);
        }
        Change::Bind(_)
        | Change::Signal(_)
        | Change::Test(..)
        | Change::Set(Value::Alpha | Value::Scale | Value::Threshold(..), _) => {
            conditions(&mut doc, s, c)?
        }
        _ => orbit_change(
            active(&mut doc, idx)?
                .orbit
                .as_mut()
                .context("missing carousel")?,
            s,
            c,
        )?,
    }
    doc.prepare(LIB)?;
    Ok(doc)
}
