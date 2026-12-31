//! Desktop layout, shared widget content and click behavior. All changes
//! stay in the editor's draft until the normal Apply step.
use super::*;
use irori_packs::share::studio::widgets_edit::{StageChange as Change, stage_layout as layout};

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

impl Editor {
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
            let text = t(match v {
                Presentation::Native => "addons.scene.origin.auto",
                Presentation::ConsoleGrid => "addons.stage.presentation.console",
                Presentation::Cinema => "bigpicture.layout.cinema",
                Presentation::Minimal => "addons.stage.presentation.minimal",
                Presentation::Arcade => "addons.stage.presentation.arcade",
                Presentation::Dashboard => "addons.stage.presentation.dashboard",
            });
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
mod tests;
