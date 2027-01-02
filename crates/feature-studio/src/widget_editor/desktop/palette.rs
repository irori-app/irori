use super::*;
fn option(
    id: String,
    name: impl Into<SharedString>,
    p: Search,
    next: Search,
    cx: &Context<Editor>,
) -> Stateful<Div> {
    button(id, name, next == p, Edit::Set(Set::Search(next)), cx)
}
fn dimension(
    id: &str,
    n: u8,
    range: (u8, u8),
    set: impl Fn(u8) -> Search,
    cx: &Context<Editor>,
) -> Div {
    let name = match id {
        "width" | "results" => t("settings.pair.width"),
        _ => t("addons.studio.height"),
    };
    let mut r = row().child(label(name));
    for (v, title) in [
        (n.saturating_sub(2).max(range.0), "−"),
        (n.saturating_add(2).clamp(range.0, range.1), "+"),
    ] {
        if title == "+" {
            r = r.child(label(if n == 0 {
                t("addons.scene.origin.auto").to_string()
            } else if id == "height" {
                format!("{:.1} rem", f32::from(n) / 10.)
            } else {
                format!("{n} rem")
            }));
        }
        r = r.child(button(
            format!("{id}-{title}"),
            title,
            false,
            Edit::Set(Set::Search(set(v))),
            cx,
        ));
    }
    if matches!(id, "lines" | "results") {
        r = r.child(button(
            format!("{id}-auto"),
            t("addons.scene.origin.auto"),
            n == 0,
            Edit::Set(Set::Search(set(0))),
            cx,
        ));
    }
    r
}
impl Editor {
    pub(in crate::widget_editor) fn search_panel(&self, cx: &Context<Self>) -> Div {
        let p = self.panel.desk.search;
        let edit = |next| Edit::Set(Set::Search(next));
        let pos = choice_row(
            row(),
            "trigger",
            p.trigger,
            [
                (Trigger::Left, t("addons.widgets.left")),
                (Trigger::Center, t("addons.studio.center")),
                (Trigger::Right, t("addons.widgets.right")),
                (Trigger::Sidebar, t("library.look.focus_sidebar")),
                (Trigger::Bottom, t("addons.widgets.bottom")),
            ],
            |trigger| edit(Search { trigger, ..p }),
            cx,
        );
        let looks = choice_row(
            row(),
            "look",
            p.look,
            [
                (Look::Standard, t("library.look.reset")),
                (Look::Icon, t("settings.art.icon")),
                (Look::Compact, t("library.look.row_size_compact")),
                (Look::Expanded, t("addons.studio.text")),
            ],
            |look| edit(Search { look, ..p }),
            cx,
        );
        let dialog = choice_row(
            row(),
            "anchor",
            p.anchor,
            [
                (Anchor::Auto, t("addons.scene.origin.auto")),
                (Anchor::Top, t("addons.widgets.top")),
                (Anchor::Center, t("addons.studio.center")),
                (Anchor::Bottom, t("addons.widgets.bottom")),
                (Anchor::Left, t("addons.widgets.left")),
                (Anchor::Right, t("addons.widgets.right")),
            ],
            |anchor| edit(Search { anchor, ..p }),
            cx,
        );
        let toggle =
            |id: &'static str, title: SharedString, field: fn(&mut Search) -> &mut bool| {
                let mut next = p;
                let value = field(&mut next);
                let active = *value;
                *value = !active;
                button(id, title, active, edit(next), cx)
            };
        let size = |id, range, field: fn(&mut Search) -> &mut u8| {
            let mut original = p;
            let current = *field(&mut original);
            dimension(
                id,
                current,
                range,
                |value| {
                    let mut next = p;
                    *field(&mut next) = value;
                    next
                },
                cx,
            )
        };
        let outline = toggle("outline", t("settings.addons.layout.border"), |s| {
            &mut s.outline
        });
        let clear = toggle("clear", t("addons.widgets.clear"), |s| &mut s.clear);
        let preview = toggle("preview", t("addons.label.preview"), |s| &mut s.preview);
        let reset = button(
            "reset-palette",
            t("library.look.reset"),
            false,
            edit(Search::default()),
            cx,
        );
        v_flex()
            .w_full()
            .gap_2()
            .child(label(format!("Ctrl+K · {}", t("addons.compose.position"))))
            .child(pos)
            .child(looks)
            .child(size("width", (8, 52), |s| &mut s.width))
            .child(size("height", (16, 24), |s| &mut s.height))
            .child(row().child(outline).child(clear))
            .child(label(t("addons.studio.panel")))
            .child(dialog)
            .child(size("results", (24, 68), |s| &mut s.results))
            .child(size("lines", (12, 36), |s| &mut s.lines))
            .child(row().child(preview).child(reset))
    }
    pub(in crate::widget_editor) fn search_preview(
        &self,
        available: f32,
        cx: &Context<Self>,
    ) -> Div {
        let p = self.panel.desk.search;
        let a = cx.theme().primary;
        let width = match p.look {
            Look::Icon => 2.4,
            Look::Compact => f32::from(p.width.min(14)),
            _ => f32::from(p.width),
        };
        let (x, y) = match p.trigger {
            Trigger::Sidebar => (0.5, 3.),
            Trigger::Left => (0.5, 0.5),
            Trigger::Right => (16. - width / 4., 0.5),
            Trigger::Bottom => (8. - width / 8., 10.),
            _ => (8. - width / 8., 0.5),
        };
        let w = f32::from(if p.results == 0 { 52 } else { p.results }) / 5.;
        let h = f32::from(if p.lines == 0 { 28 } else { p.lines }) / 5.;
        let dx = match p.anchor {
            Anchor::Left => 0.5,
            Anchor::Right => 16. - w,
            _ => 8. - w / 2.,
        };
        let dy = match p.anchor {
            Anchor::Bottom => 10. - h,
            Anchor::Top | Anchor::Auto => 2.,
            _ => 6. - h / 2.,
        };
        let mut list = v_flex().flex_1().gap_1();
        for i in 0..4 {
            list = list.child(
                div()
                    .rounded_sm()
                    .w_full()
                    .h(rems(0.3))
                    .bg(a.opacity(if i == 0 { 0.8 } else { 0.25 })),
            );
        }
        let scale = ((available - 2.).max(9.) / 16.5).min(2.5);
        let mut scene = div()
            .relative()
            .w(rems(16.5 * scale))
            .h(rems(11.5 * scale))
            .overflow_hidden()
            .rounded_lg()
            .bg(cx.theme().background)
            .border_1()
            .border_color(cx.theme().border)
            .child(
                div()
                    .absolute()
                    .left_0()
                    .top_0()
                    .h_full()
                    .w(rems(1.3 * scale))
                    .bg(a.opacity(0.07)),
            )
            .child(
                div()
                    .absolute()
                    .left(rems(x * scale))
                    .top(rems(y * scale))
                    .w(rems(width / 4. * scale))
                    .h(rems(f32::from(p.height) / 22. * scale))
                    .rounded_full()
                    .border_1()
                    .border_color(a.opacity(if p.outline { 1. } else { 0. }))
                    .bg(a.opacity(if p.clear { 0.1 } else { 0.42 })),
            )
            .child(
                h_flex()
                    .absolute()
                    .left(rems(dx * scale))
                    .top(rems(dy * scale))
                    .w(rems(w * scale))
                    .h(rems(h * scale))
                    .gap_1()
                    .rounded_md()
                    .bg(cx.theme().secondary)
                    .p_2()
                    .child(list)
                    .when(p.preview && w >= 9.2, |d| {
                        d.child(
                            div()
                                .flex_1()
                                .h_full()
                                .rounded_md()
                                .overflow_hidden()
                                .child({
                                    let spec = irori_packs::desktop::ImageSpec::for_slot(
                                        &self.panel.desk.images,
                                        "search",
                                        None,
                                        None,
                                    );
                                    if let Some(game) = self.example(cx) {
                                        crate::host::components::GameCover::new(game)
                                            .width(rems((w * scale / 2. - 1.).max(1.)))
                                            .height(rems((h * scale - 1.).max(1.)))
                                            .image(spec)
                                            .into_any_element()
                                    } else {
                                        images::sample(0, spec, h * scale, "Tide".into(), true)
                                            .into_any_element()
                                    }
                                }),
                        )
                    }),
            );
        for (id, title, x, y, anchor) in [
            ("west", "←", 0.2, 4.8, Anchor::Left),
            ("north", "↑", 7.25, 0.15, Anchor::Top),
            ("east", "→", 14.3, 4.8, Anchor::Right),
            ("south", "↓", 7.25, 9.25, Anchor::Bottom),
            ("middle", "◎", 7.25, 4.8, Anchor::Center),
        ] {
            let target = option(
                format!("diagram-{id}"),
                title,
                p,
                Search { anchor, ..p },
                cx,
            )
            .w(rems(2.))
            .h(rems(2.))
            .rounded_full()
            .bg(if p.anchor == anchor {
                a
            } else {
                cx.theme().background
            })
            .text_color(if p.anchor == anchor {
                cx.theme().primary_foreground
            } else {
                cx.theme().foreground
            });
            scene = scene.child(
                div()
                    .absolute()
                    .left(rems((x * scale).min(16.5 * scale - 2.)))
                    .top(rems((y * scale).min(11.5 * scale - 2.)))
                    .child(target),
            )
        }
        let mut rail = row();
        for (trigger, title) in [
            (Trigger::Left, "↖"),
            (Trigger::Center, "↑"),
            (Trigger::Right, "↗"),
            (Trigger::Sidebar, "←"),
            (Trigger::Bottom, "↓"),
        ] {
            rail = rail.child(
                option(
                    format!("diagram-{trigger:?}"),
                    title,
                    p,
                    Search { trigger, ..p },
                    cx,
                )
                .flex_1(),
            );
        }
        v_flex()
            .w_full()
            .gap_2()
            .child(label(t("addons.label.preview")))
            .child(scene)
            .child(label(t("addons.compose.position")))
            .child(rail)
    }
}
