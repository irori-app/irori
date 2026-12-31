use super::*;
use crate::cards::SampleState;
use controls::{btn, row};
use drag::{Handle, handle};
use templates::{Shape, Slot};

struct Sample<'a> {
    doc: &'a Scene,
    d: &'a Desk,
    colors: (gpui_kit::Rgba, gpui_kit::Rgba, gpui_kit::Hsla),
}
impl Sample<'_> {
    fn name(&self, i: usize) -> SharedString {
        let fallback = preview::sample(i).title;
        self.d.local.as_ref().map_or_else(
            || {
                if i < 3 {
                    fallback.into()
                } else {
                    format!("{} · {}", fallback, i / 3 + 1).into()
                }
            },
            |l| l.title(i, fallback),
        )
    }
    fn picture(&self, i: usize, h: f32, wide: bool) -> Div {
        self.d
            .local
            .as_ref()
            .and_then(|l| l.picture(i, wide, h))
            .unwrap_or_else(|| canvas::art(h, i, wide))
    }
    fn media(&self, slot: Option<Slot>, i: usize, w: f32, h: f32, wide: bool) -> Option<Div> {
        use crate::host::settings::widgets::GameImage;
        let images = &self.doc.widgets.as_ref()?.desk.images;
        let recipe = self
            .doc
            .cards
            .as_ref()
            .and_then(|book| book.bindings.get(&slot?))
            .map(|b| b.use_id.as_str());
        let key = match slot {
            None => "orbit",
            Some(Slot::Game) => "game",
            Some(Slot::Grid) => "grid",
            Some(Slot::List) => "list",
            Some(Slot::Shelf) => "shelf",
            Some(Slot::Feature) => "feature",
            Some(Slot::Details) => "details",
        };
        let spec = irori_packs::desktop::ImageSpec::for_slot(images, key, recipe, None);
        if spec.source == GameImage::Auto {
            return None;
        }
        Some(
            self.d
                .local
                .as_ref()
                .and_then(|l| l.image(i, spec, w, h))
                .unwrap_or_else(|| {
                    crate::widgets::images::sample(i, spec, h, self.name(i), wide).w(rems(w))
                }),
        )
    }
    fn card(&self, index: usize, slot: Slot, w: f32, h: f32, scale: f32) -> AnyElement {
        let name = self.name(index);
        let local = self.d.local.as_ref().and_then(|l| l.game(index));
        let template = self.doc.cards.as_ref().and_then(|b| b.resolve(slot));
        if let Some(t) = template
            && let Some(el) = crate::cards::preview_state(
                t,
                (w / scale, h / scale),
                scale,
                self.colors,
                (name.clone(), local),
                &|cw, ch, shape| {
                    self.media(Some(slot), index, cw, ch, shape == Shape::Wide)
                        .unwrap_or_else(|| self.picture(index, ch, shape == Shape::Wide))
                        .w(rems(cw))
                        .into_any_element()
                },
                SampleState {
                    installed: (self.d.tool == Tool::Layers || local.is_none())
                        .then_some(self.d.installed),
                    favourite: Some(self.d.fav),
                    selected: Some(index == self.d.game),
                    played: Some(self.d.played),
                },
            )
        {
            return el;
        }
        self.media(Some(slot), index, w, h, true)
            .unwrap_or_else(|| self.picture(index, h, true))
            .w(rems(w))
            .child(
                div()
                    .absolute()
                    .bottom_1()
                    .left_1()
                    .rounded_md()
                    .bg(self.colors.0)
                    .text_xs()
                    .child(name),
            )
            .into_any_element()
    }
    fn shelf(
        &self,
        o: &Orbit,
        (width, height): (f32, f32),
        w: &mut Window,
        cx: &mut Context<Sheet>,
    ) -> Div {
        let d = self.d;
        let play = d.tool == Tool::Play;
        let draw = d.tool == Tool::Orbit;
        let mut out = div().relative().size_full().overflow_hidden();
        let Some(pose) = o.states.get(orbit_key(o, &d.sel)) else {
            return out;
        };
        let h = (height - if height > 5. && width > 9. { 2.2 } else { 0. }).max(0.05);
        let from = d.play.as_ref().and_then(|p| {
            let ms = p.start.elapsed().as_secs_f32() * 1000.;
            if ms >= o.duration() as f32 || pack_theme::scene::safety(w, cx).immediate() {
                return None;
            }
            if w.is_visible() && w.is_window_active() {
                w.request_animation_frame();
            }
            Some((o.states.get(&p.pose)?, p.delta, o.sample(ms)))
        });
        let aspect = width / h;
        let cache_key = {
            use std::hash::{Hash as _, Hasher as _};
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            d.revision.hash(&mut hasher);
            orbit_key(o, &d.sel).hash(&mut hasher);
            d.game.hash(&mut hasher);
            aspect.to_bits().hash(&mut hasher);
            if let Some((_, delta, progress)) = from {
                delta.hash(&mut hasher);
                (progress * 1000.).round().to_bits().hash(&mut hasher);
            }
            hasher.finish()
        };
        let cached = d
            .orbit_cache
            .borrow()
            .as_ref()
            .filter(|(k, _)| *k == cache_key)
            .map(|(_, v)| v.clone());
        let positions = cached.unwrap_or_else(|| {
            let computed = crate::orbit::positions(pose, from, 9, d.game, aspect);
            *d.orbit_cache.borrow_mut() = Some((cache_key, computed.clone()));
            computed
        });
        for (i, step, [x, y, cw, ch, tilt, k]) in positions {
            let (cw, ch) = ((cw * width).clamp(0.02, width), (ch * h).clamp(0.02, h));
            let radius = w.rem_size() * 0.375;
            let sample = preview::sample(i);
            let source = sample.image(true);
            let picture = if let Some(pic) = self.media(None, i, cw, ch, true) {
                pic.into_any_element()
            } else if let Some(local) = d.local.as_ref().and_then(|l| l.picture(i, true, ch)) {
                local.into_any_element()
            } else if cx.has_global::<art::Samples>()
                && let Some(Ok(image)) = w.use_asset::<art::Samples>(&source, cx)
            {
                let inset = if step == 0 {
                    gpui_kit::px(1.)
                } else {
                    gpui_kit::Pixels::ZERO
                };
                crate::orbit::tilted(image, tilt, (radius - inset).max(gpui_kit::Pixels::ZERO))
            } else {
                canvas::art(ch, i, true).into_any_element()
            };
            let item = div()
                .absolute()
                .left(rems((x * width - cw * 0.5).clamp(0., width - cw)))
                .top(rems((y * h - ch * 0.5).clamp(0., h - ch)))
                .w(rems(cw))
                .h(rems(ch))
                .rounded(radius)
                .overflow_hidden()
                .when(step == 0, |el| el.border_1().border_color(self.colors.2))
                .opacity(if step == 0 { 1. } else { k.clamp(0.5, 1.) })
                .child(picture);
            if play {
                out = out.child(
                    item.id(("try-orbit", i))
                        .cursor_pointer()
                        .aria_label(sample.title)
                        .on_click(cx.listener(move |ed, _, w, cx| {
                            cx.stop_propagation();
                            ed.command(
                                if step == 0 {
                                    Command::Detail(i)
                                } else {
                                    Command::Move(step)
                                },
                                w,
                                cx,
                            );
                        })),
                );
            } else {
                out = out.child(item);
            }
        }
        if draw {
            out = out.child(curve(
                pose.path.map(|[x, y, _]| [x, y]),
                (width, h),
                true,
                d,
                cx,
            ));
        }
        if height > 5. && width > 9. {
            let mut bar = h_flex().absolute().bottom_0().w_full().gap_1().child(btn(
                "shelf-prev",
                "‹",
                false,
                Command::Move(-1),
                cx,
            ));
            if pose.on.contains_key(&stage::Event::Toggle) {
                bar = bar.child(btn("shelf-toggle", "◫", false, Command::Toggle, cx));
            }
            bar = bar
                .child(btn("shelf-next", "›", false, Command::Move(1), cx))
                .child(
                    div()
                        .text_xs()
                        .flex_1()
                        .truncate()
                        .text_color(self.colors.1)
                        .child(self.name(d.game)),
                );
            out = out.child(bar);
        }
        out
    }
    fn grid(&self, slot: Slot, (width, height): (f32, f32), cx: &Context<Sheet>) -> Div {
        let list = slot == Slot::List;
        let columns = if list {
            1
        } else if slot == Slot::Shelf {
            5
        } else {
            (width / 15.).floor().clamp(1., 4.) as usize
        };
        let gap = 0.32;
        let cw = ((width + gap) / columns as f32 - gap).max(0.05);
        let ch = if list {
            3.5
        } else if slot == Slot::Shelf {
            height
        } else {
            cw * 0.56
        };
        let mut items = div().size_full().relative().overflow_hidden();
        for i in 0..if slot == Slot::Shelf { 5 } else { 9 } {
            let top = (ch + gap) * (i / columns) as f32;
            if top >= height {
                break;
            }
            let selected = i == self.d.game;
            let cell = div()
                .absolute()
                .w(rems(cw))
                .h(rems(ch))
                .left(rems((i % columns) as f32 * (cw + gap)))
                .top(rems(top))
                .rounded_md()
                .overflow_hidden()
                .when(selected && self.d.tool == Tool::Play, |e| {
                    e.border_2().border_color(self.colors.2)
                })
                .child(self.card(
                    i,
                    slot,
                    cw,
                    ch,
                    if list {
                        0.75
                    } else {
                        (cw / 16.).clamp(0.32, 1.)
                    },
                ));
            if self.d.tool == Tool::Play {
                items = items.child(
                    cell.id((
                        if slot == Slot::Shelf {
                            "shelf-try"
                        } else {
                            "grid-try"
                        },
                        i,
                    ))
                    .cursor_pointer()
                    .on_click(cx.listener(move |ed, _, w, cx| {
                        cx.stop_propagation();
                        ed.command(
                            if selected {
                                Command::Detail(i)
                            } else {
                                Command::Pick(i)
                            },
                            w,
                            cx,
                        );
                    })),
                );
            } else {
                items = items.child(cell);
            }
        }
        items
    }
}
pub(super) fn curve(
    points: [[f32; 2]; 4],
    (width, h): (f32, f32),
    path: bool,
    d: &Desk,
    cx: &Context<Sheet>,
) -> Div {
    let color = cx.theme().primary;
    let mut layer = div().relative().w(rems(width)).h(rems(h));
    let [a, b, c, e] = points;
    for i in 0..=44 {
        let t = i as f32 / 44.;
        let u = 1. - t;
        let pos =
            |a, b, c, e| u * u * u * a + 3. * u * u * t * b + 3. * u * t * t * c + t * t * t * e;
        layer = layer.child(
            div()
                .absolute()
                .left(relative(pos(a[0], b[0], c[0], e[0])))
                .top(relative(pos(a[1], b[1], c[1], e[1])))
                .size(rems(0.17))
                .bg(color)
                .rounded_full(),
        );
    }
    for (i, [x, y]) in points.into_iter().enumerate() {
        if !path && (i == 0 || i == 3) {
            continue;
        }
        let kind = if path {
            PointKind::Path(i)
        } else {
            PointKind::Ease(i - 1)
        };
        let knob = div()
            .debug_selector(move || format!("orbit-knot-{i}"))
            .id((if path { "point" } else { "ease" }, i))
            .cursor_pointer()
            .absolute()
            .left(rems((x * width - 0.62).clamp(0., (width - 1.25).max(0.))))
            .top(rems((y * h - 0.62).clamp(0., (h - 1.25).max(0.))))
            .size(rems(1.25))
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .border_1()
            .border_color(color)
            .bg(if !path || d.point == i {
                color
            } else {
                cx.theme().background
            })
            .text_color(if !path || d.point == i {
                cx.theme().primary_foreground
            } else {
                cx.theme().foreground
            })
            .text_xs()
            .child((if path { i + 1 } else { i }).to_string())
            .on_click(cx.listener(move |ed, _, w, cx| {
                cx.stop_propagation();
                if path {
                    ed.command(Command::Point(i), w, cx);
                }
            }));
        layer = layer.child(handle(knob, Handle::Point(kind, width, h), d, cx));
    }
    layer
}
fn handles((width, height): (f32, f32), d: &Desk, cx: &Context<Sheet>) -> Div {
    let grip = |kind, label: &'static str| {
        let knob = div()
            .id(label)
            .absolute()
            .size(rems(1.4))
            .rounded_md()
            .flex()
            .items_center()
            .justify_center()
            .bg(cx.theme().primary)
            .text_color(cx.theme().primary_foreground)
            .cursor_pointer()
            .child(label)
            .when(kind == PointKind::Move, |e| e.top_0().left_0())
            .when(kind == PointKind::Size, |e| e.bottom_0().right_0());
        handle(knob, Handle::Point(kind, width, height), d, cx)
    };
    div()
        .absolute()
        .inset_0()
        .child(grip(PointKind::Move, "✥"))
        .child(grip(PointKind::Size, "↘"))
}

pub(super) fn preview(
    doc: &Scene,
    l: &Layout,
    d: &Desk,
    (width, height): (f32, f32),
    colors: (gpui_kit::Rgba, gpui_kit::Rgba, gpui_kit::Hsla),
    w: &mut Window,
    cx: &mut Context<Sheet>,
) -> Div {
    let sample = Sample { doc, d, colors };
    let mut root = div()
        .w(rems(width))
        .h(rems(height))
        .relative()
        .overflow_hidden()
        .rounded_md()
        .bg(colors.0);
    if let Some(i) = d.detail
        && d.tool == Tool::Play
    {
        return root.child(sample.picture(i, height * 0.7, true)).child(
            row()
                .child(btn(
                    "detail-back",
                    t("game.page.back"),
                    false,
                    Command::Pick(i),
                    cx,
                ))
                .child(controls::title(sample.name(i)))
                .child(region_title(Region::Details)),
        );
    }
    let edit = d.tool == Tool::Arrange;
    for (key, r) in model::nodes(doc) {
        let Some(&[x, y, b, a]) = l.areas.get(&key) else {
            continue;
        };
        let (cw, ch) = ((width * b).max(0.2), (height * a).max(0.2));
        let selected = key == d.sel.node && d.tool != Tool::Play;
        let mut region = div()
            .absolute()
            .top(rems(y * height))
            .left(rems(x * width))
            .w(rems(cw))
            .h(rems(ch))
            .rounded_md()
            .overflow_hidden();
        if let Some(o) = l.orbit.as_ref().filter(|o| o.node == key) {
            region = region.child(sample.shelf(o, (cw, ch), w, cx));
        } else if let Some(r) = r {
            if r.shelf() {
                region = region.child(sample.grid(Slot::Shelf, (cw, ch), cx));
            } else if r != Region::Space {
                region = region.child(sample.card(
                    d.game,
                    if r == Region::Details {
                        Slot::Details
                    } else {
                        Slot::Feature
                    },
                    cw,
                    ch,
                    (cw / 16.).clamp(0.35, 1.),
                ));
            }
        } else {
            region = region.child(sample.grid(
                if l.view == Some(View::List) {
                    Slot::List
                } else {
                    Slot::Grid
                },
                (cw, ch),
                cx,
            ));
        }
        if selected && edit {
            region = region.child(handles((width, height), d, cx));
        }
        if d.tool == Tool::Play {
            root = root.child(region);
            continue;
        }
        let target = key.clone();
        let hit = region
            .id(SharedString::from(format!("area-{key}")))
            .cursor_pointer()
            .border_1()
            .border_color(if selected {
                colors.2
            } else {
                cx.theme().border
            })
            .hover(move |s| s.border_color(colors.2))
            .on_click(cx.listener(move |ed, _, w, cx| {
                cx.stop_propagation();
                ed.command(Command::Node(target.clone()), w, cx)
            }));
        root = root.child(drag::dropzone(hit, key, cx));
    }
    if edit && d.sel.snap {
        for at in [0.25, 0.5, 0.75] {
            root = root
                .child(
                    div()
                        .absolute()
                        .top(relative(at))
                        .w_full()
                        .h(px(1.))
                        .bg(colors.2.opacity(0.35)),
                )
                .child(
                    div()
                        .absolute()
                        .left(relative(at))
                        .h_full()
                        .w(px(1.))
                        .bg(colors.2.opacity(0.35)),
                );
        }
    }
    root
}
