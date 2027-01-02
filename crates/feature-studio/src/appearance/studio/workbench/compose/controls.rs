use super::*;
use gpui_kit::Stateful;
pub(super) fn btn(
    id: impl Into<SharedString>,
    text: impl Into<SharedString>,
    on: bool,
    cmd: impl Into<Command>,
    cx: &Context<Sheet>,
) -> Stateful<Div> {
    let cmd = cmd.into();
    crate::chip(id.into(), text.into(), on, crate::Chip::Composition, cx).on_click(cx.listener(
        move |ed, _, w, cx| {
            cx.stop_propagation();
            ed.command(cmd.clone(), w, cx)
        },
    ))
}
pub(super) fn row() -> Div {
    h_flex().w_full().flex_wrap().gap_1().min_w_0()
}
pub(super) fn title(label: impl Into<SharedString>) -> Div {
    div()
        .mt_1()
        .min_w_0()
        .truncate()
        .text_sm()
        .font_semibold()
        .child(label.into())
}
pub(super) fn slider(
    d: &Desk,
    key: &'static str,
    label: SharedString,
    field: Value,
    [lo, hi, v]: [f32; 3],
    width: f32,
    cx: &Context<Sheet>,
) -> Div {
    let accent = cx.theme().primary;
    let range = (hi - lo).max(0.0001);
    let k = ((v - lo) / range).clamp(0., 1.);
    let (value, delta) = match field {
        Value::Turn | Value::Roll => (format!("{v:.0}°"), 1.),
        Value::Duration => (format!("{v:.0} ms"), 10.),
        Value::Threshold(..) => (format!("{v:.0}"), 1.),
        Value::Depth(_) => (format!("{v:.2}"), 0.05),
        _ => (format!("{:.0}%", 100. * v), 0.01),
    };
    let bar = || {
        div()
            .absolute()
            .top(rems(0.45))
            .rounded_full()
            .h(rems(0.22))
    };
    let track = div()
        .id(key)
        .w(rems(width))
        .max_w_full()
        .relative()
        .h(rems(1.15))
        .cursor_col_resize()
        .child(bar().w_full().bg(cx.theme().border))
        .child(bar().w(relative(k)).bg(accent))
        .child(
            div()
                .absolute()
                .left(relative(k))
                .ml(rems(-0.34))
                .top(rems(0.2))
                .rounded_full()
                .size(rems(0.68))
                .bg(accent),
        );
    let adjust = |sign: f32, name: &'static str| {
        btn(
            format!("{key}-{name}"),
            name,
            false,
            Change::Set(field, (v + sign * delta).clamp(lo, hi)),
            cx,
        )
    };
    v_flex()
        .w_full()
        .gap_0()
        .child(
            h_flex()
                .w_full()
                .gap_1()
                .child(div().flex_1().min_w_0().truncate().text_sm().child(label))
                .child(adjust(-1., "−"))
                .child(div().text_sm().child(value))
                .child(adjust(1., "+")),
        )
        .child(drag::handle(
            track,
            drag::Handle::Scalar(field, lo, hi, v, width),
            d,
            cx,
        ))
}
fn starters(d: &Desk, doc: Option<&Scene>, width: f32, cx: &Context<Sheet>) -> Div {
    let mut ui = v_flex()
        .gap_3()
        .py_4()
        .w_full()
        .items_center()
        .child(title(t("addons.scene.choose")));
    let mut tiles = row().justify_center();
    for (i, clear) in [false, true].into_iter().enumerate() {
        let wide = (width * 0.43).min(24.);
        let mut poster = h_flex().w_full().gap_1();
        for j in 0..3 {
            poster = poster.child(if clear {
                div()
                    .rounded_md()
                    .bg(cx.theme().foreground.opacity(0.08))
                    .h(rems(wide * 0.44))
                    .flex_1()
            } else {
                canvas::art(wide * 0.44, j, true).min_w_0().flex_1()
            });
        }
        let label = if clear {
            t("addons.compose.blank")
        } else {
            "Prisma".into()
        };
        let cmd = if doc.is_some() {
            Command::Confirm(clear)
        } else {
            Command::Modify(Change::Start(clear))
        };
        tiles = tiles.child(
            btn(
                format!("starter-{i}"),
                label,
                d.confirm == Some(clear),
                cmd,
                cx,
            )
            .flex_col()
            .gap_2()
            .py_2()
            .w(rems(wide))
            .child(poster),
        );
    }
    ui = ui.child(tiles);
    if let Some(clear) = d.confirm {
        ui = ui.child(toolbar!(btn, row().justify_center(), cx;
            "confirm-library" => t("addons.compose.replace"), Change::Start(clear), true;
            "cancel-library" => t("settings.common.cancel"), Command::Cancel;
        ));
    } else if doc.is_some_and(|scene| scene.composition.is_some()) {
        if doc.is_some_and(|d| layout_at(d, 0).is_some()) {
            ui = ui.child(btn(
                "stay",
                t("game.page.back"),
                false,
                Command::Presets,
                cx,
            ));
        } else {
            ui = ui.child(btn(
                "current-library",
                t("ui.exe_picker.badge_current"),
                true,
                Change::Convert,
                cx,
            ));
        }
    }
    ui
}
/// List controls keep positional IDs even when their translated labels change.
pub(super) fn indexed<T, S: Into<SharedString>, C: Into<Command>>(
    group: Div,
    prefix: &str,
    items: impl IntoIterator<Item = T>,
    control: impl Fn(usize, T) -> (S, bool, C),
    cx: &Context<Sheet>,
) -> Div {
    group.children(items.into_iter().enumerate().map(|(i, item)| {
        let (label, active, command) = control(i, item);
        btn(format!("{prefix}-{i}"), label, active, command, cx)
    }))
}
pub(super) fn rules(doc: &Scene, d: &Desk, cx: &Context<Sheet>) -> Div {
    let Some(book) = &doc.cards else { return row() };
    indexed(
        row(),
        "board-rule",
        &book.layouts,
        |i, l| (scope_label(&l.when), i == d.sel.index, Command::Rule(i)),
        cx,
    )
}
pub(super) fn scope_label(s: &stage::Scope) -> SharedString {
    let mut items = Vec::new();
    for text in [&s.category, &s.collection, &s.platform]
        .into_iter()
        .flatten()
    {
        items.push(if text == "favourites" {
            region_title(Region::Favourites).to_string()
        } else {
            text.clone()
        });
    }
    if let Some(width) = s.min_width {
        items.push(format!("≥ {width} rem"));
    }
    if items.is_empty() {
        t("addons.label.all")
    } else {
        items.join(" · ").into()
    }
}

impl Sheet {
    pub(in crate::appearance) fn visual_board(
        &self,
        d: &Desk,
        s: &State,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let size = crate::host::style::visible_size(w);
        let width = (size.width / w.rem_size() - 4.5).max(16.);
        let height = (size.height / w.rem_size() - 8.).max(12.);
        let mut body = v_flex()
            .w_full()
            .min_w_0()
            .gap_2()
            .id("studio-library-designer")
            .track_focus(&s.focus)
            .capture_action(
                cx.listener(|ed, _: &gpui_kit::component::dialog::Cancel, w, cx| {
                    if !cx.stop_active_drag(w) {
                        ed.visual_toggle(w, cx);
                    }
                    w.prevent_default();
                    cx.stop_propagation();
                }),
            )
            .on_action(cx.listener(|ed, _: &crate::host::gamepad::Back, w, cx| {
                if !cx.stop_active_drag(w) {
                    ed.visual_toggle(w, cx);
                }
                cx.stop_propagation();
            }))
            .on_key_down(cx.listener(|ed, e: &KeyDownEvent, w, cx| {
                if ed
                    .desk
                    .as_ref()
                    .is_some_and(|d| d.input.focus_handle(cx).is_focused(w))
                {
                    return;
                }
                let cmd = match e.keystroke.key.as_str() {
                    "left" => Command::Move(-1),
                    "right" => Command::Move(1),
                    "space" => Command::Toggle,
                    "escape" => Command::Close,
                    "z" if e.keystroke.modifiers.control => {
                        ed.history(e.keystroke.modifiers.shift, w, cx);
                        cx.stop_propagation();
                        return;
                    }
                    _ => return,
                };
                ed.command(cmd, w, cx);
                cx.stop_propagation();
            }));
        if let Some(e) = &d.error {
            body = body.child(muted(cx, e.clone()));
        }
        let preview = d.drag.as_ref().filter(|_| cx.has_active_drag());
        let current = self.session.current().scenes.get(LIB);
        let doc = preview.map(|p| &p.0).or(current);
        let root = drag::root(body, cx);
        let inner = if let Some(doc) = doc
            && let Some(l) = layout_at(doc, d.sel.index)
            && !d.preset
        {
            self.author(d, doc, l, (width, height), w, cx)
        } else {
            starters(d, current, width, cx)
        };
        root.child(inner)
            .max_h(rems(height + 0.5))
            .overflow_y_scroll()
            .into_any_element()
    }
    fn author(
        &self,
        d: &Desk,
        doc: &Scene,
        l: &Layout,
        (width, height): (f32, f32),
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut tabs = row();
        for (key, tool) in [
            ("addons.scene.simple", Tool::Simple),
            ("addons.scene.advanced", Tool::Arrange),
            ("addons.compose.orbit", Tool::Orbit),
            ("addons.scene.motion", Tool::Timing),
            ("addons.compose.rules", Tool::Layers),
            ("addons.compose.context", Tool::Scope),
            ("addons.compose.preview", Tool::Play),
        ] {
            if matches!(tool, Tool::Timing | Tool::Orbit) && l.orbit.is_none() {
                continue;
            }
            tabs = tabs.child(btn(key, t(key), tool == d.tool, Command::Tool(tool), cx));
        }
        let compact = width < 42.;
        let playing = d.tool == Tool::Play;
        let rail = if playing || compact {
            0.
        } else {
            (width * 0.3).clamp(16.5, 22.)
        };
        let cw = (width - rail - 0.8).max(14.);
        let ch = (height - if width < 60. { 8. } else { 5. }).max(13.);
        let h = if compact && !playing {
            (ch * 0.62).max(13.)
        } else {
            ch
        };
        let bar = if playing {
            rules(doc, d, cx)
        } else {
            toolbar!(btn, row(), cx;
                "starter-gallery" => t("addons.scene.choose"), Command::Presets;
                "scope-toggle" => scope_label(&l.when), Command::Tool(Tool::Scope), d.tool == Tool::Scope;
            )
                .child(muted(
                    cx,
                    format!(
                        "{} / {}",
                        d.sel.index + 1,
                        doc.cards.as_ref().map_or(0, |b| b.layouts.len())
                    ),
                ))
        };
        let bar = bar.child(btn(
            "use-local",
            t("addons.lab.games"),
            d.local.is_some(),
            Command::Local,
            cx,
        ));
        let colors = if let Some(state) = &self.studio {
            let (panel, fg, _, accent) =
                state
                    .work
                    .swatches
                    .colors(self.session.current(), false, state.work.light);
            (panel, fg, accent)
        } else {
            (
                cx.theme().background.into(),
                cx.theme().foreground.into(),
                cx.theme().primary,
            )
        };
        let canvas = board::preview(doc, l, d, (cw, h), colors, w, cx);
        let mut split = h_flex()
            .w_full()
            .items_start()
            .gap_2()
            .when(compact, |e| e.flex_col())
            .child(canvas);
        if !playing {
            let rw = if compact { cw } else { rail };
            let panel = inspector::panel(d, doc, l, rw - 1.5, cx);
            split = split.child(
                v_flex()
                    .id(SharedString::from(format!("author-{}", d.tool as u8)))
                    .w(rems(rw))
                    .max_h(rems(ch))
                    .min_w_0()
                    .px_2()
                    .pb_3()
                    .overflow_y_scroll()
                    .child(panel),
            );
        }
        v_flex()
            .w_full()
            .gap_2()
            .child(tabs)
            .child(bar)
            .child(split)
    }
}
