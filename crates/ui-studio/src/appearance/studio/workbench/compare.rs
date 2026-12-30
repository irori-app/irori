//! Read-only comparison of the opened document and the current edit.
//! Screen selection never changes the selection, history or scroll in Layout.
use super::*;
use crate::host::pack_theme::scene;
use crate::labels::label;
use gpui_kit::StatefulInteractiveElement as _;
mod dependencies;
mod pair;
use pair::Pair;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Item {
    Palette,
    Layout(Surface),
}
impl Item {
    fn label(self) -> SharedString {
        match self {
            Self::Palette => t("settings.addons.target.desktop"),
            Self::Layout(screen) => label(screen),
        }
    }
}

enum Side {
    Classic,
    Invalid,
    Scene(Box<PreviewScene>),
}
impl Side {
    fn load(design: &Design, surface: Surface) -> Self {
        let Some(raw) = design
            .scenes
            .get(surface.id)
            .filter(|scene| scene.composition.is_some())
        else {
            return Self::Classic;
        };
        match raw.prepare(surface.id) {
            Ok(doc) => Self::Scene(Box::new(PreviewScene::new(doc))),
            Err(_) => Self::Invalid,
        }
    }
}

pub(in super::super) struct Comparison {
    items: Vec<Item>,
    report: dependencies::Report,
    details: bool,
    selected: Item,
    pair: Option<Entity<Pair>>,
    pub(super) scrolls: [gpui_kit::ScrollHandle; 2],
}

impl Comparison {
    fn prepare(session: &Session, s: &State, cx: &App) -> Self {
        let a = session.original();
        let b = session.current();
        let scope = b.draft.scope;
        let mut items: Vec<_> = available(scope, cx)
            .into_iter()
            .filter(|screen| {
                [a, b].iter().any(|d| {
                    d.scenes
                        .get(screen.id)
                        .is_some_and(|scene| scene.composition.is_some())
                })
            })
            .map(Item::Layout)
            .collect();
        if scope.desktop() {
            items.push(Item::Palette);
        }
        let changed = |item: &Item| match item {
            Item::Layout(surface) => a.scenes.get(surface.id) != b.scenes.get(surface.id),
            Item::Palette => false,
        };
        let selected = s
            .comparison
            .as_ref()
            .map(|c| c.selected)
            .filter(|item| items.contains(item))
            .or_else(|| {
                s.work
                    .surface
                    .map(Item::Layout)
                    .filter(|item| items.contains(item))
            })
            .or_else(|| items.iter().copied().find(changed))
            .or_else(|| items.first().copied())
            .unwrap_or(Item::Palette);
        Self {
            items,
            report: dependencies::Report::build(b),
            details: s.comparison.as_ref().is_some_and(|c| c.details),
            selected,
            pair: None,
            scrolls: Default::default(),
        }
    }

    fn step(&self, forward: bool) -> Option<Item> {
        let i = self.items.iter().position(|item| *item == self.selected)?;
        let n = self.items.len();
        self.items
            .get((i + if forward { 1 } else { n - 1 }) % n)
            .copied()
    }
}

impl Sheet {
    pub(in crate::appearance) fn refresh_comparison(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(s) = &mut self.studio else { return };
        if s.work.zoom == 0 {
            s.work.zoom = 100;
        }
        let state = Comparison::prepare(&self.session, s, cx);
        let item = state.selected;
        s.comparison = Some(state);
        self.show_comparison(item, w, cx);
    }

    fn show_comparison(&mut self, item: Item, w: &mut Window, cx: &mut Context<Self>) {
        let Some(s) = &mut self.studio else { return };
        let Some(c) = &mut s.comparison else { return };
        if self.busy || s.pane != Page::Compare || !c.items.contains(&item) {
            return;
        }
        s.focus.focus(w, cx);
        release_images(s.images.take(), cx);
        c.selected = item;
        c.pair = None;
        for scroll in &c.scrolls {
            scroll.set_offset(Default::default());
        }
        match item {
            Item::Palette => self.compare_palette(w, cx),
            Item::Layout(surface) => {
                let mut sides = [self.session.original(), self.session.current()]
                    .map(|d| Side::load(d, surface));
                if let Some(pair) = &self.comparing {
                    for (side, choices) in sides.iter_mut().zip(pair) {
                        if let Side::Scene(sample) = side
                            && let Some(choice) = choices.get(surface.id)
                        {
                            sample.choices = sample.doc.choices(choice).unwrap_or_default();
                        }
                    }
                }
                let owner = cx.weak_entity();
                c.pair = Some(cx.new(|cx| Pair::new(owner, surface, sides, cx)));
                cx.notify();
            }
        }
    }

    pub(in super::super) fn compare_key(
        &mut self,
        key: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(c) = self.studio.as_ref().and_then(|s| s.comparison.as_ref()) else {
            return false;
        };
        let item = match key {
            "left" | "right" => c.step(key == "right"),
            "up" | "down" if c.pair.is_some() => {
                for sc in &c.scrolls {
                    let mut point = sc.offset();
                    let step = sc.bounds().size.height * 0.65;
                    point.y = (point.y + if key == "up" { step } else { -step })
                        .clamp(-sc.max_offset().y, gpui_kit::px(0.));
                    sc.set_offset(point);
                }
                cx.notify();
                return true;
            }
            "pageup" | "pagedown" => Some(Item::Palette).filter(|p| c.items.contains(p)),
            _ => None,
        };
        if let Some(item) = item {
            if item != c.selected {
                self.show_comparison(item, w, cx);
            }
            return true;
        }
        false
    }

    pub(in super::super) fn comparison(
        &self,
        s: &State,
        w: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let Some(c) = &s.comparison else {
            return div().into_any_element();
        };
        let mut menu = h_flex().gap_1().w_full().flex_wrap();
        let idx = c
            .items
            .iter()
            .position(|i| *i == c.selected)
            .unwrap_or_default();
        let name = format!("{}/{} · {}", idx + 1, c.items.len(), c.selected.label());
        for (id, next, arrow, key) in [
            ("compare-previous", false, "‹", "ui.collections.previous"),
            ("compare-next", true, "›", "ui.collections.next"),
        ] {
            let Some(item) = c.step(next) else { continue };
            let owner = cx.entity();
            let mut btn = CapsuleBtn::outline(id, arrow.into())
                .debug(id)
                .off(self.busy || item == c.selected)
                .on_press(move |_, w, cx| {
                    owner.update(cx, |ed, cx| ed.show_comparison(item, w, cx))
                });
            let hint: SharedString = format!("{} · {}", t(key), item.label()).into();
            btn.a11y_label = Some(hint.clone());
            btn.tooltip = Some(hint);
            menu = menu.child(btn);
            if !next {
                menu = menu.child(div().text_sm().child(name.clone()));
            }
        }
        let item = Item::Palette;
        if c.items.contains(&item) {
            let owner = cx.entity();
            menu = menu.child(
                button("studio-prev-desktop", item.label(), c.selected == item)
                    .off(self.busy || c.selected == item)
                    .on_press(move |_, w, cx| {
                        owner.update(cx, |ed, cx| ed.show_comparison(item, w, cx))
                    }),
            );
        }
        if self.comparing.is_some() && c.pair.is_some() {
            let owner = cx.entity();
            let current = s.width;
            let next = match current {
                960 => 1280,
                1280 => 1920,
                1920 => 2560,
                _ => 960,
            };
            menu = menu.child(
                CapsuleBtn::outline("pair-width", format!("{current} px").into())
                    .md()
                    .debug("pair-width")
                    .off(self.busy)
                    .tip_a11y(format!("{current} → {next} px").into())
                    .on_press(move |_, w, cx| {
                        owner.update(cx, |ed, cx| {
                            if let Some(s) = &mut ed.studio {
                                s.width = next;
                                s.work.preset_width = Some(next);
                                ed.refresh_comparison(w, cx);
                            }
                        })
                    }),
            );
        }
        let content = if let Some(pair) = &c.pair {
            Pair::element(pair, &c.scrolls, w, cx)
        } else {
            self.palette_pair(s, cx)
        };
        let now = &self.session.current().scenes;
        let old = &self.session.original().scenes;
        let changed = now
            .iter()
            .filter(|(id, doc)| old.get(*id) != Some(*doc))
            .count()
            + old.keys().filter(|id| !now.contains_key(*id)).count();
        let panel = now.get("desktop.library").and_then(|d| d.widgets.as_ref());
        let mut summary = h_flex()
            .flex_wrap()
            .gap_2()
            .rounded_lg()
            .p_2()
            .bg(cx.theme().secondary.opacity(0.6))
            .text_sm()
            .child(format!("{} · {changed}", t("addons.studio.changed")));
        if let Some(panel) = panel {
            summary = summary.child(format!(
                "{} · {}",
                t("ui.studio.widgets"),
                panel.tiles.len()
            ));
            if panel.desk.images != Default::default() {
                summary = summary.child(t("settings.media.images"));
            }
        }
        let owner = cx.entity();
        let title = format!(
            "{} · {} {}",
            t("addons.studio.dependencies"),
            c.report.len(),
            if c.details { "⌃" } else { "⌄" }
        );
        summary = summary.child(
            CapsuleBtn::outline("studio-deps", title.into())
                .debug("studio-deps")
                .on_press(move |_, _, cx| {
                    owner.update(cx, |ed, cx| {
                        if let Some(c) = ed.studio.as_mut().and_then(|s| s.comparison.as_mut()) {
                            c.details = !c.details;
                            cx.notify();
                        }
                    })
                }),
        );
        v_flex()
            .gap_2()
            .w_full()
            .child(summary)
            .when(c.details, |el| el.child(c.report.view(cx)))
            .child(menu)
            .child(content)
            .child(muted(cx, t("addons.share.privacy")))
            .into_any_element()
    }

    fn layout_pair(
        &self,
        s: &State,
        surface: Surface,
        pair: &[Side; 2],
        scrolls: &[gpui_kit::ScrollHandle; 2],
        w: &Window,
        cx: &App,
    ) -> AnyElement {
        let ws = &s.work;
        let big = scenes::target(surface.id) == PackTarget::Bigpicture;
        let rem = f32::from(w.rem_size());
        let target = |d: &Design| {
            crate::host::theme::preview_rem(big, d.draft.desktop.typography, cx).unwrap_or(rem)
        };
        let (width, height) = ws.sample_size(s.width, target(self.session.current()));
        let size = crate::host::style::visible_size(w);
        let cap = if self.comparing.is_some() { 36. } else { 56. };
        let space = ((f32::from(size.width) / rem - 8.).clamp(12., cap) / 2. - 0.5).max(1.);
        let limit = (f32::from(size.height) / rem - 18.).clamp(9., 21.);
        let mut ratio = (space * rem / f32::from(width)).min(1.);
        let mut row = h_flex().w_full().gap_2().items_start();
        // Resolve each side in the same target pixels before fitting either one.
        let [original, edited] = pair;
        let views = [
            (
                "before",
                "addons.studio.before",
                self.session.original(),
                original,
            ),
            (
                "after",
                "addons.studio.after",
                self.session.current(),
                edited,
            ),
        ]
        .map(|(tag, key, d, side)| {
            let viewport = samples::viewport(width, ws.zoom, target(d));
            let plan = match side {
                Side::Scene(scene) => samples::resolve(
                    &scene.doc,
                    viewport,
                    ws.facts(),
                    &scene.choices,
                    &d.draft,
                    cx,
                ),
                _ => None,
            };
            if let Some(plan) = &plan {
                ratio = ratio
                    .min(limit * rem / (plan.height.max(1.) * viewport.rem_px * viewport.zoom));
            }
            (tag, key, d, side, viewport, plan)
        });
        for ((tag, key, d, side, viewport, plan), scroll) in views.into_iter().zip(scrolls) {
            let (panel, fg, bg, accent) = ws.swatches.colors(d, big, ws.light);
            let mut body = div()
                .id(tag)
                .track_scroll(scroll)
                .w_full()
                .min_w_0()
                .max_h(rems(limit + 0.5))
                .overflow_y_scroll()
                .overflow_x_hidden()
                .bg(bg)
                .rounded_lg()
                .p_1()
                .flex()
                .justify_center()
                .items_start();
            if let (Side::Scene(scene), Some(plan)) = (side, plan) {
                let scale = ratio * viewport.rem_px * viewport.zoom / rem;
                let paint = canvas::Paint {
                    board_width: plan.nodes.first().map_or(0., |n| n.rect.width),
                    spacing: plan.spacing,
                    display: plan.display,
                    prepared: &scene.doc,
                    colors: (panel, fg, accent),
                    units: overview::Scale {
                        rem: scale,
                        pixel: ratio,
                    },
                    card_row: samples::row(surface, &d.draft, &plan, viewport, height, cx),
                    focused: samples::focused(&plan, ws),
                };
                let render = scene::draw(
                    &plan,
                    scale,
                    |p| canvas::sample_block(p, ws, &paint, canvas::Interaction::Preview(tag)),
                    |_, el| el,
                );
                body = body.child(
                    div()
                        .w(rems(viewport.usable_rem() * scale))
                        .flex_shrink_0()
                        .child(render),
                );
            } else {
                let label = if matches!(side, Side::Classic) {
                    "addons.scene.legacy"
                } else {
                    "addons.share.wrong"
                };
                body = body.child(div().text_sm().text_color(fg).p_2().child(t(label)));
            }
            row = row.child(
                v_flex()
                    .id(if tag == "before" {
                        "original-layout"
                    } else {
                        "edited-layout"
                    })
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .child(muted(
                        cx,
                        format!("{} · {width} × {height} · {}%", t(key), ws.zoom),
                    ))
                    .child(body),
            );
        }
        row.into_any_element()
    }
}
