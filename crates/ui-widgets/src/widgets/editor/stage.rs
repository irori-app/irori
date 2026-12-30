//! Desktop layout, shared widget content and click behavior. All changes
//! stay in the editor's draft until the normal Apply step.
use super::*;
use std::collections::BTreeMap;
#[derive(Clone, Copy)]
pub(super) enum Change {
    Presentation(Presentation),
    Rail(Rail),
    Entrance(Entrance),
    Mask(Mask),
    Shadow,
    Gradient,
    Follow,
    Add(Pane),
    Size(u8),
    Clear,
    Link,
    Unlink,
    Click(Action),
    Observe,
}

fn op(c: Change) -> Edit {
    Edit::Set(Set::Design(c))
}

fn title(p: Pane) -> SharedString {
    match p {
        Pane::Collection => t("shell.nav.library"),
        Pane::Banner => t("addons.studio.banner"),
        Pane::Top => t("addons.widgets.top"),
        Pane::Bottom => t("addons.widgets.bottom"),
        Pane::Left => t("addons.widgets.left"),
        Pane::Right => t("addons.widgets.right"),
    }
}

const ZONES: [Pane; 5] = [
    Pane::Left,
    Pane::Right,
    Pane::Top,
    Pane::Bottom,
    Pane::Banner,
];

fn layout(p: &Panel, n: u8) -> BTreeMap<Pane, [u8; 4]> {
    let occupied = |pane: Pane| pane.zone().is_some_and(|z| p.in_zone(z));
    let mut map = BTreeMap::new();
    let mut x = 0;
    let mut y = 0;
    let mut w = 100;
    let mut h = 100;
    for k in [Pane::Banner, Pane::Top, Pane::Bottom]
        .into_iter()
        .filter(|k| occupied(*k))
    {
        let side = if occupied(Pane::Banner) && occupied(Pane::Top) && occupied(Pane::Bottom) {
            20
        } else {
            n
        };
        h -= side;
        map.insert(k, [0, if k == Pane::Bottom { y + h } else { y }, 100, side]);
        if k != Pane::Bottom {
            y += side
        }
    }
    for k in [Pane::Left, Pane::Right]
        .into_iter()
        .filter(|k| occupied(*k))
    {
        w -= n;
        map.insert(k, [if k == Pane::Right { x + w } else { x }, y, n, h]);
        if k == Pane::Left {
            x += n
        }
    }
    map.insert(Pane::Collection, [x, y, w, h]);
    map
}

fn link(p: &mut Panel, index: usize) -> Option<usize> {
    let mut copy = p.tiles.get(index)?.clone();
    if p.tiles.len() >= LIMIT || !copy.mount().is_empty() {
        return None;
    }
    let stage = p.desk.stage.get_or_insert_with(Default::default);
    let mut names = (1..=4 * LIMIT).map(|n| format!("part-{n}")).filter(|id| {
        !p.tiles.iter().any(|tile| tile.id == *id)
            && !stage.links.contains_key(id)
            && !stage.links.values().any(|v| v == id)
    });
    let name = if copy.id.is_empty() {
        names.next()?
    } else {
        copy.id.clone()
    };
    copy.id = names.next()?;
    copy.layout.cell = None;
    copy.layout.locked = false;
    let source = stage
        .links
        .get(&name)
        .cloned()
        .unwrap_or_else(|| name.clone());
    stage.links.insert(copy.id.clone(), source);
    p.tiles[index].id = name;
    p.tiles.insert(index + 1, copy);
    Some(index + 1)
}

impl Editor {
    pub(super) fn edit_stage(&mut self, change: Change) {
        let i = self.selection;
        let mut p = self.panel.clone();
        let stage = p.desk.stage.get_or_insert_with(Default::default);
        match change {
            Change::Presentation(v) => stage.presentation = v,
            Change::Rail(v) => stage.rail = v,
            Change::Entrance(v) => stage.entrance = v,
            Change::Mask(v) => stage.mask = v,
            Change::Shadow => stage.shadow = !stage.shadow,
            Change::Gradient => stage.gradient = !stage.gradient,
            Change::Follow => stage.follow_orbit = !stage.follow_orbit,
            Change::Clear => stage.panes.clear(),
            Change::Size(_) | Change::Add(_) => {
                if let Change::Add(k) = change
                    && let Some(z) = k.zone()
                    && !p.in_zone(z)
                {
                    if p.tiles.len() == LIMIT {
                        self.error = Some(t("addons.shelf.limit"));
                        return;
                    }
                    let mut tile = Tile::new(match k {
                        Pane::Left => Source::Selection,
                        Pane::Right => Source::Activity,
                        Pane::Top => Source::Shelf,
                        Pane::Bottom => Source::Playtime,
                        _ => Source::Resume,
                    });
                    tile.layout.zone = z;
                    p.tiles.push(tile);
                }
                let cells = layout(&p, if let Change::Size(n) = change { n } else { 25 });
                p.desk.stage.get_or_insert_with(Default::default).panes = cells;
            }
            Change::Link => {
                let Some(at) = link(&mut p, i) else { return };
                self.selection = at;
                self.layer = 0;
            }
            Change::Unlink => {
                if let Some(tile) = p.tiles.get(i)
                    && let Some(id) = stage.links.remove(&tile.id)
                    && let Some(src) = p.tiles.iter().find(|t| t.id == id)
                {
                    p.tiles[i].parts = src.parts.clone();
                    self.layer = 0;
                }
            }
            Change::Click(_) | Change::Observe => {
                let Some(part) = p.tiles.get_mut(i).and_then(|t| t.parts.get_mut(self.layer))
                else {
                    return;
                };
                let b = part.binding.get_or_insert_with(Default::default);
                if let Change::Click(action) = change {
                    b.click = action;
                } else {
                    b.follow = !b.follow;
                }
                if **b == Binding::default() {
                    part.binding = None;
                }
            }
        }
        if p.desk.stage.as_deref() == Some(&Stage::default()) {
            p.desk.stage = None
        }
        if p.valid() {
            self.panel = p
        } else {
            self.error = Some(t("addons.shelf.limit"))
        }
    }

    pub(super) fn stage_preview(&self, col: f32, cx: &Context<Self>) -> Div {
        let panel = &self.panel;
        let base = Stage::default();
        let s = panel.desk.stage.as_deref().unwrap_or(&base);
        let mut d = v_flex().gap_3().w_full().child(
            row()
                .child(button(
                    "stage-back",
                    t("shell.nav.library"),
                    false,
                    Edit::Tool(Tool::Shelf),
                    cx,
                ))
                .child(label(t("addons.studio.flow"))),
        );
        let cells = if s.panes.is_empty() {
            layout(panel, 25)
        } else {
            s.panes.clone()
        };
        let mut screen = div()
            .relative()
            .w_full()
            .h(rems((col * 0.48).clamp(12., 22.)))
            .bg(cx.theme().secondary.opacity(0.4))
            .rounded_lg();
        let ratio = |v| gpui_kit::relative(f32::from(v) / 100.);
        let accent = cx.theme().primary;
        for (key, [x, y, w, h]) in cells {
            let main = key == Pane::Collection;
            let block = v_flex()
                .items_center()
                .justify_center()
                .size_full()
                .gap_1()
                .overflow_hidden()
                .rounded_lg()
                .border_1()
                .border_color(accent.opacity(if main { 0.72 } else { 0.21 }))
                .bg(accent.opacity(if main { 0.12 } else { 0.04 }))
                .when(main, |d| {
                    d.child(
                        h_flex()
                            .gap_1()
                            .children((0..3).map(|i| art(i).size(rems(1.8)).rounded_md())),
                    )
                })
                .child(label(title(key)));
            screen = screen.child(
                div()
                    .absolute()
                    .left(ratio(x))
                    .top(ratio(y))
                    .w(ratio(w))
                    .h(ratio(h))
                    .p_1()
                    .child(block),
            );
        }
        d = d.child(screen);
        if panel.desk.shelf.recipe != Recipe::Classic {
            return d.child(button(
                "stage-classic",
                t("settings.option.nav_sounds.classic"),
                false,
                Edit::Set(Set::Shelf(Shelf {
                    recipe: Recipe::Classic,
                    ..panel.desk.shelf
                })),
                cx,
            ));
        }
        let mut zones = row().child(label(t("addons.widgets.add")));
        for k in ZONES {
            if k.zone().is_some_and(|z| !panel.in_zone(z)) {
                zones = zones.child(button(
                    format!("stage-add-{k:?}"),
                    format!("+ {}", title(k)),
                    false,
                    op(Change::Add(k)),
                    cx,
                ));
            }
        }
        let mut sizes = row().child(label(t("addons.compose.size"))).child(button(
            "stage-auto",
            t("addons.scene.origin.auto"),
            s.panes.is_empty(),
            op(Change::Clear),
            cx,
        ));
        for n in [20, 25, 30] {
            sizes = sizes.child(button(
                format!("stage-width-{n}"),
                format!("{n}%"),
                s.panes == layout(panel, n) && s.panes.len() > 1,
                op(Change::Size(n)),
                cx,
            ));
        }
        d.child(zones).child(sizes)
    }

    pub(super) fn stage_options(&self, cx: &Context<Self>) -> Div {
        let base = Stage::default();
        let s = self.panel.desk.stage.as_deref().unwrap_or(&base);
        let mut nav = row();
        for (v, name) in [
            (Rail::Native, t("addons.scene.origin.auto")),
            (Rail::Top, t("addons.widgets.top")),
            (Rail::Bottom, t("addons.widgets.bottom")),
            (Rail::Floating, t("addons.stage.floating")),
            (Rail::Compact, t("library.look.density_compact")),
        ] {
            nav = nav.child(button(
                format!("stage-rail-{v:?}"),
                name,
                s.rail == v,
                op(Change::Rail(v)),
                cx,
            ))
        }
        let mut motion = row();
        for (v, name) in [
            (Entrance::Native, t("addons.scene.origin.auto")),
            (Entrance::Cascade, t("addons.scene.stagger")),
            (Entrance::Panorama, t("addons.scene.slide")),
            (Entrance::Curtain, t("addons.stage.curtain")),
        ] {
            motion = motion.child(button(
                format!("stage-motion-{v:?}"),
                name,
                s.entrance == v,
                op(Change::Entrance(v)),
                cx,
            ))
        }
        let mut masks = row();
        for (v, name) in [
            (Mask::Native, t("addons.scene.origin.auto")),
            (Mask::Round, t("addons.stage.round")),
            (Mask::Arch, t("addons.stage.arch")),
            (Mask::Cut, t("addons.stage.cut")),
        ] {
            masks = masks.child(button(
                format!("stage-mask-{v:?}"),
                name,
                s.mask == v,
                op(Change::Mask(v)),
                cx,
            ))
        }
        let mut looks = row();
        for v in Presentation::ALL {
            let text = match v {
                Presentation::Native => t("addons.scene.origin.auto"),
                Presentation::ConsoleGrid => SharedString::from("Console"),
                _ => SharedString::from(format!("{v:?}")),
            };
            looks = looks.child(button(
                format!("stage-look-{v:?}"),
                text,
                s.presentation == v,
                op(Change::Presentation(v)),
                cx,
            ));
        }
        v_flex()
            .gap_2()
            .child(label(t("addons.studio.flow")))
            .child(looks)
            .child(label(t("addons.stage.dock")))
            .child(nav)
            .child(label(t("addons.lab.sequence")))
            .child(motion)
            .child(label(t("addons.shelf.corners")))
            .child(masks)
            .child(
                row()
                    .child(button(
                        "stage-gradient",
                        t("addons.widgets.gradient"),
                        s.gradient,
                        op(Change::Gradient),
                        cx,
                    ))
                    .child(button(
                        "stage-shadow",
                        t("addons.studio.ink"),
                        s.shadow,
                        op(Change::Shadow),
                        cx,
                    )),
            )
            .child(button(
                "stage-follow",
                t("addons.stage.follow"),
                s.follow_orbit,
                op(Change::Follow),
                cx,
            ))
    }

    pub(super) fn interactions(&self, tile: &Tile, cx: &Context<Self>) -> Div {
        let mut r = row();
        let links = self.panel.desk.stage.as_deref().map(|s| &s.links);
        if links.is_some_and(|m| m.contains_key(&tile.id)) {
            return r.child(button(
                "part-unlink",
                t("addons.scene.unlink"),
                true,
                op(Change::Unlink),
                cx,
            ));
        }
        if self.panel.tiles.len() < LIMIT && tile.mount().is_empty() {
            r = r.child(button(
                "part-link",
                t("addons.stage.link"),
                false,
                op(Change::Link),
                cx,
            ));
        }
        let Some(part) = tile.parts.get(self.layer) else {
            return r;
        };
        let b = part.binding.as_deref();
        if part.source == Source::Selection {
            r = r.child(button(
                "part-follow",
                t("addons.scene.select"),
                b.is_some_and(|b| b.follow),
                op(Change::Observe),
                cx,
            ));
        } else if matches!(
            part.source,
            Source::Shelf
                | Source::Resume
                | Source::Pin
                | Source::Rediscover
                | Source::Random
                | Source::Extension
        ) {
            let value = b.map_or(Action::Details, |b| b.click);
            r = r
                .child(button(
                    "part-open",
                    t("addons.scene.origin.auto"),
                    value == Action::Details,
                    op(Change::Click(Action::Details)),
                    cx,
                ))
                .child(button(
                    "part-inspect",
                    t("addons.stage.inspect"),
                    value == Action::Inspect,
                    op(Change::Click(Action::Inspect)),
                    cx,
                ))
                .child(button(
                    "part-toggle",
                    t("addons.stage.toggle"),
                    value == Action::Toggle,
                    op(Change::Click(Action::Toggle)),
                    cx,
                ));
        }
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_zone_combination_keeps_the_native_collection_reachable() {
        for bits in 0..(1 << ZONES.len()) {
            let mut panel = Panel::default();
            for (i, pane) in ZONES.into_iter().enumerate() {
                if bits & (1 << i) != 0 {
                    let mut tile = Tile::new(Source::Clock);
                    tile.layout.zone = pane.zone().unwrap();
                    panel.tiles.push(tile);
                }
            }
            for size in [20, 25, 30] {
                let panes = layout(&panel, size);
                assert_eq!(panes.len(), panel.tiles.len() + 1);
                let area: u32 = panes
                    .values()
                    .map(|v| u32::from(v[2]) * u32::from(v[3]))
                    .sum();
                assert_eq!(area, 10000);
                panel.desk.stage = Some(Box::new(Stage {
                    panes,
                    ..Stage::default()
                }));
                assert!(panel.valid(), "{bits} at {size}%");
                let stage = panel.desk.stage.as_ref().unwrap();
                assert!(stage.fits(&panel, 100., 48.));
                assert!(!stage.fits(&panel, 20., 10.));
            }
        }
    }

    #[test]
    fn linking_a_copy_reuses_the_source_and_preserves_each_fallback() {
        let mut p = Panel::default();
        let mut reserved = Tile::new(Source::News);
        reserved.id = "part-1".into();
        p.tiles.extend([reserved, Tile::new(Source::Clock)]);
        assert_eq!(link(&mut p, 1), Some(2));
        assert_eq!(link(&mut p, 2), Some(3));
        assert!(p.valid());
        assert_eq!(p.tiles[1].id, "part-2");
        let saved = p.snapshot();
        p.tiles[1].parts = Tile::new(Source::Playtime).parts;
        p.tiles[2].layout.zone = Zone::Right;
        let mut resolved = p.clone();
        resolved.expand_links();
        assert_eq!(resolved.tiles[2].layout.zone, Zone::Right);
        assert_eq!(resolved.tiles[2].parts, p.tiles[1].parts);
        assert_eq!(resolved.tiles[3].parts, p.tiles[1].parts);
        p.tiles.remove(1);
        p.expand_links();
        assert_eq!(p.tiles[1].parts, saved.tiles[2].parts);
        p.restore(saved.clone());
        assert_eq!(p.snapshot(), saved);
        p.tiles.resize(LIMIT, Tile::new(Source::Clock));
        assert_eq!(link(&mut p, 1), None);
    }
}
