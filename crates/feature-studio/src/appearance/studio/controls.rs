use super::*;
use crate::host::components::{
    ColorWheel, ColorWheelPick, ColorWheelReset, ColorWheelTarget, standard_color_wheel_labels,
};

const PAGE: usize = 4;
const RESET: i32 = 2;

impl Sheet {
    pub(super) fn key(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        let Some(s) = &mut self.studio else { return };
        if self.busy || !s.focus.is_focused(w) {
            return;
        }
        let key = e.keystroke.key.as_str();
        let mods = &e.keystroke.modifiers;
        let pane = s.pane;
        if pane == Page::Layout
            && mods.alt
            && !mods.control
            && !mods.platform
            && self.nudge(key, mods.shift, w, cx)
        {
            cx.stop_propagation();
            w.prevent_default();
            return;
        }
        if !mods.modified()
            && match pane {
                Page::Layout => self.arrange_key(key, w, cx),
                Page::Looks => self.welcome_key(key, w, cx) || self.look_key(key, w, cx),
                Page::Start => self.project_key(key, w, cx),
                Page::Compare => self.compare_key(key, w, cx),
                _ => false,
            }
        {
            cx.stop_propagation();
            w.prevent_default();
            return;
        }
        let Some(s) = &mut self.studio else { return };
        let n = s.fields(self.session.current().draft.scope).len();
        match key {
            "z" | "y" if mods.control || mods.platform => {
                self.history(key == "y" || mods.shift, w, cx)
            }
            _ if mods.modified() || n == 0 => return,
            "up" | "down" => {
                s.index = (s.index + if key == "up" { n - 1 } else { 1 }) % n;
                cx.notify();
            }
            "pageup" | "pagedown" => self.page(key == "pagedown", w, cx),
            "left" | "right" => self.adjust(if key == "left" { -1 } else { 1 }, w, cx),
            "backspace" | "delete" => self.adjust(RESET, w, cx),
            "space" | "enter" => self.adjust(0, w, cx),
            _ => return,
        }
        cx.stop_propagation();
        w.prevent_default();
    }

    pub(super) fn page(&mut self, next: bool, w: &mut Window, cx: &mut Context<Self>) {
        let Some(s) = &mut self.studio else { return };
        let n = s
            .fields(self.session.current().draft.scope)
            .len()
            .div_ceil(PAGE);
        if n > 0 {
            s.index = ((s.index / PAGE + if next { 1 } else { n - 1 }) % n) * PAGE;
            s.focus.focus(w, cx);
            cx.notify();
        }
    }
    pub(super) fn adjust(&mut self, delta: i32, w: &mut Window, cx: &mut Context<Self>) {
        let Some(s) = &self.studio else { return };
        if self.busy {
            return;
        }
        let Some(key) = s
            .fields(self.session.current().draft.scope)
            .get(s.index)
            .copied()
        else {
            return;
        };
        s.focus.focus(w, cx);
        if delta == 0
            && key
                .color(&self.session.current().draft.desktop.seed)
                .is_some()
        {
            self.wheel(key, w, cx);
            return;
        }
        let reset = (delta == RESET).then(|| self.session.original().clone());
        let mut next = self.session.current().clone();
        key.adjust_local(
            &mut next,
            if delta == 0 { 1 } else { delta },
            reset.as_ref(),
        );
        if let Err(error) = next.check_options() {
            notify_error(key.title(), &error, w, cx);
            return;
        }
        self.session.change(|d| *d = next);
        cx.notify();
    }
    fn wheel(&self, key: Key, w: &mut Window, cx: &mut Context<Self>) {
        let color = |design: &Design| {
            key.color(&design.draft.desktop.seed)
                .unwrap_or_default()
                .trim_start_matches('#')
                .to_owned()
        };
        let hex = color(self.session.current());
        let fallback = color(self.session.original());
        let label = key.title();
        let weak = cx.weak_entity();
        let wheel = cx.new(|cx| {
            ColorWheel::new(
                ColorWheelTarget {
                    hex: &hex,
                    fallback_hex: &fallback,
                    reset: ColorWheelReset::DefaultHex(fallback.clone()),
                    pair_hex: None,
                },
                standard_color_wheel_labels(label.clone(), t("settings.addons.action.reset")),
                vec![],
                crate::host::components::color_wheel::wheel_image(),
                move |pick, released, _, cx| {
                    if released
                        && let ColorWheelPick::Hex(color) = pick
                        && let Some(view) = weak.upgrade()
                    {
                        view.update(cx, |ed, cx| {
                            ed.session.change(|d| key.set_color(d, format!("#{color}")));
                            cx.notify();
                        });
                    }
                },
                w,
                cx,
            )
            .compact()
        });
        open_modal_shell(
            ModalShellSpec {
                scroll: Some(("studio-wheel".into(), 26.)),
                ..ModalShellSpec::new(label, 21.)
            },
            Rc::new(move |_, _| wheel.clone().into_any_element()),
            Some(Rc::new(|_, cx| {
                modal_footer(
                    None,
                    vec![
                        CapsuleBtn::primary("studio-done", t("settings.addons.action.close"))
                            .on_press(|_, w, cx| w.close_dialog(cx))
                            .into_any_element(),
                    ],
                    cx,
                )
            })),
            w,
            cx,
        );
    }

    fn control(
        &self,
        ix: usize,
        key: Key,
        delta: i32,
        off: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let (icon, tag, hint) = match delta {
            RESET => (I::RotateCcw, "reset", "settings.addons.action.reset"),
            0 => (I::Palette, "edit", "settings.common.edit"),
            -1 => (I::ChevronLeft, "less", "settings.stepper.decrease"),
            _ => (I::ChevronRight, "more", "settings.stepper.increase"),
        };
        let id = format!("studio-{tag}-{ix}");
        let view = cx.entity();
        CapsuleBtn::new(ElementId::Name(id.clone().into()), CapsuleBtnVariant::Ghost)
            .btn_icon(icon)
            .tip_a11y(format!("{} · {}", key.title(), t(hint)).into())
            .debug(id)
            .off(self.busy || off)
            .on_press(move |_, w, cx| {
                view.update(cx, |ed, cx| {
                    if let Some(s) = &mut ed.studio {
                        s.index = ix;
                    }
                    ed.adjust(delta, w, cx);
                })
            })
            .into_any_element()
    }

    pub(super) fn controls(&self, s: &State, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let d = self.session.current();
        let keys = s.fields(d.draft.scope);
        let n = keys.len().div_ceil(PAGE);
        let wide = workbench::fit::side_by_side(w);
        let mut body = v_flex().min_w_0().gap_2();
        if s.pane == Page::Options {
            body = body.child(muted(cx, t("addons.studio.controls")));
        } else if !wide {
            body = body.child(super::preview::cards(&s.sample, d, cx));
        }
        let mut pages = h_flex().gap_2().justify_center();
        for (id, next, label) in [
            ("studio-prev", false, "ui.collections.previous"),
            ("studio-next", true, "ui.collections.next"),
        ] {
            let v = cx.entity();
            if next {
                pages = pages.child(muted(cx, format!("{} / {n}", s.index / PAGE + 1)));
            }
            pages = pages.child(
                CapsuleBtn::ghost(id, t(label))
                    .debug(id)
                    .off(self.busy)
                    .on_press(move |_, w, cx| v.update(cx, |ed, cx| ed.page(next, w, cx))),
            );
        }
        body = body.child(pages);
        for (ix, key) in keys
            .into_iter()
            .enumerate()
            .skip(s.index / PAGE * PAGE)
            .take(PAGE)
        {
            let value = key.shown(d);
            let mut restored = d.clone();
            key.adjust_local(&mut restored, 0, Some(self.session.original()));
            let same = restored == *d;
            let origin = if same {
                s.source.clone()
            } else {
                t("addons.label.custom")
            };
            let color = key
                .color(&d.draft.desktop.seed)
                .and_then(crate::palette::parse_seed_hex);
            body = body.child(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .justify_between()
                    .gap_1()
                    .rounded_md()
                    .px_2()
                    .py_1()
                    .border_1()
                    .border_color(if ix == s.index {
                        cx.theme().primary
                    } else {
                        gpui_kit::transparent_black()
                    })
                    .child(
                        v_flex()
                            .min_w_0()
                            .flex_1()
                            .child(div().text_sm().child(key.title()))
                            .child(muted(cx, origin).truncate()),
                    )
                    .child(
                        h_flex()
                            .gap_1()
                            .when_some(color, |line, c| {
                                line.child(div().size(rems(1.)).rounded_md().bg(c))
                                    .child(self.control(ix, key, 0, false, cx))
                            })
                            .child(self.control(ix, key, -1, false, cx))
                            .child(div().text_sm().child(value))
                            .child(self.control(ix, key, 1, false, cx))
                            .child(self.control(ix, key, RESET, same, cx)),
                    ),
            );
            if s.pane == Page::Desktop
                && let Some(sample) = self.material(ix, key, w, cx)
            {
                body = body.child(sample);
            }
        }
        if wide {
            return h_flex()
                .w_full()
                .gap_3()
                .items_start()
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_2()
                        .child(super::preview::cards(&s.sample, d, cx))
                        .child(self.canvas(s, w, cx)),
                )
                .child(
                    body.w(rems(workbench::fit::FIELDS))
                        .pl_3()
                        .flex_shrink_0()
                        .border_l_1()
                        .border_color(cx.theme().border),
                )
                .into_any_element();
        }
        body.w_full().into_any_element()
    }
}
