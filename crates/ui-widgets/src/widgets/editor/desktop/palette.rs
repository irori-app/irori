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
    name: SharedString,
    id: &str,
    n: u8,
    range: (u8, u8),
    set: impl Fn(u8) -> Search,
    cx: &Context<Editor>,
) -> Div {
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
    pub(in crate::widgets::editor) fn search_panel(&self, cx: &Context<Self>) -> Div {
        let p = self.panel.desk.search;
        let mut pos = row();
        for (trigger, k) in [
            (Trigger::Left, "addons.widgets.left"),
            (Trigger::Center, "addons.studio.center"),
            (Trigger::Right, "addons.widgets.right"),
            (Trigger::Sidebar, "library.look.focus_sidebar"),
            (Trigger::Bottom, "addons.widgets.bottom"),
        ] {
            pos = pos.child(option(
                format!("trigger-{trigger:?}"),
                t(k),
                p,
                Search { trigger, ..p },
                cx,
            ));
        }
        let mut looks = row();
        for (look, k) in [
            (Look::Standard, "library.look.reset"),
            (Look::Icon, "settings.art.icon"),
            (Look::Compact, "library.look.row_size_compact"),
            (Look::Expanded, "addons.studio.text"),
        ] {
            looks = looks.child(option(
                format!("look-{look:?}"),
                t(k),
                p,
                Search { look, ..p },
                cx,
            ));
        }
        let mut dialog = row();
        for (anchor, k) in [
            (Anchor::Auto, "addons.scene.origin.auto"),
            (Anchor::Top, "addons.widgets.top"),
            (Anchor::Center, "addons.studio.center"),
            (Anchor::Bottom, "addons.widgets.bottom"),
            (Anchor::Left, "addons.widgets.left"),
            (Anchor::Right, "addons.widgets.right"),
        ] {
            dialog = dialog.child(option(
                format!("anchor-{anchor:?}"),
                t(k),
                p,
                Search { anchor, ..p },
                cx,
            ));
        }
        v_flex()
            .w_full()
            .gap_2()
            .child(label(format!("Ctrl+K · {}", t("addons.compose.position"))))
            .child(pos)
            .child(looks)
            .child(dimension(
                t("settings.pair.width"),
                "width",
                p.width,
                (8, 52),
                |width| Search { width, ..p },
                cx,
            ))
            .child(dimension(
                t("addons.studio.height"),
                "height",
                p.height,
                (16, 24),
                |height| Search { height, ..p },
                cx,
            ))
            .child(
                row()
                    .child(button(
                        "outline",
                        t("settings.addons.layout.border"),
                        p.outline,
                        Edit::Set(Set::Search(Search {
                            outline: !p.outline,
                            ..p
                        })),
                        cx,
                    ))
                    .child(button(
                        "clear",
                        t("addons.widgets.clear"),
                        p.clear,
                        Edit::Set(Set::Search(Search {
                            clear: !p.clear,
                            ..p
                        })),
                        cx,
                    )),
            )
            .child(label(t("addons.studio.panel")))
            .child(dialog)
            .child(dimension(
                t("settings.pair.width"),
                "results",
                p.results,
                (24, 68),
                |results| Search { results, ..p },
                cx,
            ))
            .child(dimension(
                t("addons.studio.height"),
                "lines",
                p.lines,
                (12, 36),
                |lines| Search { lines, ..p },
                cx,
            ))
            .child(
                row()
                    .child(button(
                        "preview",
                        t("settings.hud.preview.title"),
                        p.preview,
                        Edit::Set(Set::Search(Search {
                            preview: !p.preview,
                            ..p
                        })),
                        cx,
                    ))
                    .child(button(
                        "reset-palette",
                        t("library.look.reset"),
                        false,
                        Edit::Set(Set::Search(Search::default())),
                        cx,
                    )),
            )
    }
    pub(in crate::widgets::editor) fn search_preview(&self, cx: &Context<Self>) -> Div {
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
        v_flex()
            .gap_2()
            .child(label(t("settings.hud.preview.title")))
            .child(
                div()
                    .relative()
                    .w(rems(16.5))
                    .max_w_full()
                    .h(rems(12.))
                    .rounded_lg()
                    .bg(cx.theme().secondary)
                    .child(
                        div()
                            .absolute()
                            .left(rems(x))
                            .top(rems(y))
                            .w(rems(width / 4.))
                            .h(rems(f32::from(p.height) / 22.))
                            .rounded_full()
                            .border_1()
                            .border_color(a.opacity(if p.outline { 1. } else { 0. }))
                            .bg(a.opacity(if p.clear { 0.1 } else { 0.4 })),
                    )
                    .child(
                        h_flex()
                            .absolute()
                            .left(rems(dx))
                            .top(rems(dy))
                            .w(rems(w))
                            .h(rems(h))
                            .gap_1()
                            .rounded_md()
                            .bg(cx.theme().background)
                            .p_1()
                            .child(list)
                            .when(p.preview && w >= 9.2, |d| {
                                d.child(
                                    div()
                                        .flex_1()
                                        .h_full()
                                        .overflow_hidden()
                                        .rounded_sm()
                                        .child(art(0)),
                                )
                            }),
                    ),
            )
    }
}
