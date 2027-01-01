//! A small, local design surface. Edit choices are shared with the generator.
use super::*;
use dx::visual::{Block, Chart, Time};
use gpui_kit::component::{StyledExt as _, input::Input};

impl Studio {
    pub(super) fn revise(&mut self, edit: impl FnOnce(&mut Recipe), cx: &mut Context<Self>) {
        let last = self.recipe.clone();
        edit(&mut self.recipe);
        if last != self.recipe {
            self.previous = Some(last);
            self.result = None;
            cx.notify();
        }
    }

    pub(super) fn valid_draft(&self) -> bool {
        self.recipe.valid_title()
            && self
                .recipe
                .source
                .as_ref()
                .is_none_or(|s| s.valid_pointer() && s.origin().is_ok())
    }

    pub(super) fn editor(&self, cx: &mut Context<Self>) -> AnyElement {
        let c = UiColors::of(cx);
        let r = &self.recipe;
        let mut tabs = h_flex().gap_1().flex_wrap();
        for (layout, label, icon) in [
            (
                Layout::Panel,
                "settings.addons.workshop.panel",
                IconName::Layers,
            ),
            (
                Layout::Collection,
                "settings.addons.workshop.collections",
                IconName::BookOpen,
            ),
            (
                Layout::Badge,
                "settings.addons.workshop.badges",
                IconName::Tags,
            ),
            (Layout::Request, "addons.canvas.request", IconName::Globe),
            (Layout::Import, "addons.canvas.import", IconName::Download),
        ] {
            let b = Button::new(label)
                .small()
                .tab_stop(true)
                .rounded(CAPSULE_RADIUS)
                .icon(icon)
                .label(t(label))
                .disabled(self.busy);
            let b = if r.layout == layout {
                b.primary()
            } else {
                b.outline()
            };
            tabs = tabs.child(b.on_click(cx.listener(move |s, _, w, cx| {
                s.revise(|r| r.select(layout), cx);
                s.sync_web(w, cx);
            })));
        }
        let undo = Button::new("undo-recipe")
            .small()
            .tab_stop(true)
            .ghost()
            .label(t("ui.diagnostics.undo"))
            .disabled(self.previous.is_none() || self.busy)
            .on_click(cx.listener(|s, _, w, cx| {
                if let Some(mut last) = s.previous.take() {
                    last.title = s.recipe.title.clone();
                    s.recipe = last;
                    s.sync_web(w, cx);
                    s.result = None;
                    cx.notify();
                }
            }));
        let mut form = v_flex().flex_1().min_w(rems(17.)).gap_2().child(
            h_flex()
                .gap_1()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(Input::new(&self.name).disabled(self.busy)),
                )
                .child(undo),
        );
        if !r.title.is_empty() && !r.valid_title() {
            form = form.child(
                div()
                    .text_sm()
                    .text_color(c.danger)
                    .child(t("addons.canvas.title_limit")),
            );
        }
        if let Some(source) = &r.source {
            form = form.child(self.web_form(source, cx));
        } else if matches!(r.layout, Layout::Panel | Layout::Collection) {
            form = form.child(self.filters(cx));
        }
        v_flex()
            .gap_2()
            .child(tabs)
            .child(
                h_flex()
                    .items_start()
                    .w_full()
                    .gap_3()
                    .flex_wrap()
                    .child(form)
                    .child(self.canvas(cx)),
            )
            .into_any_element()
    }

    fn filters(&self, cx: &mut Context<Self>) -> AnyElement {
        let r = &self.recipe;
        let d = r.design.clone().unwrap_or_default();
        let c = UiColors::of(cx);
        let chip = |key: &'static str, on: bool, edit: fn(&mut Recipe)| {
            let b = Button::new(key)
                .small()
                .rounded(CAPSULE_RADIUS)
                .tab_stop(true)
                .disabled(self.busy)
                .label(t(key));
            let b = if on {
                b.outline().icon(IconName::Check)
            } else {
                b.ghost()
            };
            b.on_click(cx.listener(move |s, _, _, cx| s.revise(edit, cx)))
        };
        let row = |key: &'static str| {
            h_flex()
                .gap_1()
                .flex_wrap()
                .child(div().text_sm().font_semibold().child(t(key)))
        };
        let mut form = v_flex()
            .gap_1()
            .w_full()
            .child(
                row("addons.canvas.preset")
                    .child(chip("settings.addons.workshop.first", false, |r| {
                        r.preset(false)
                    }))
                    .child(
                        Button::new("time-preset")
                            .small()
                            .rounded(CAPSULE_RADIUS)
                            .tab_stop(true)
                            .ghost()
                            .disabled(self.busy)
                            .label(t("addons.canvas.hours"))
                            .on_click(cx.listener(|s, _, _, cx| s.revise(|r| r.preset(true), cx))),
                    ),
            )
            .child(
                row("addons.canvas.filters")
                    .child(chip("addons.canvas.all", !d.any, |r| {
                        r.design_mut().any = false
                    }))
                    .child(chip("addons.canvas.any", d.any, |r| {
                        r.design_mut().any = true
                    })),
            )
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_1()
                    .child(chip(
                        "settings.addons.workshop.installed",
                        r.installed,
                        |r| r.installed = !r.installed,
                    ))
                    .child(chip("library.group.playtime.never", r.unplayed, |r| {
                        r.unplayed = !r.unplayed;
                        r.design_mut().time = Time::Any;
                    }))
                    .child(chip("addons.canvas.short", d.time == Time::Short, |r| {
                        toggle_time(r, Time::Short)
                    }))
                    .child(chip("addons.canvas.long", d.time == Time::Long, |r| {
                        toggle_time(r, Time::Long)
                    })),
            )
            .child(
                row("addons.canvas.order")
                    .child(chip("library.sort.title", r.alphabetical, |r| {
                        r.alphabetical = !r.alphabetical;
                        r.design_mut().most_played = false;
                    }))
                    .child(chip("addons.canvas.most", d.most_played, |r| {
                        r.alphabetical = false;
                        let d = r.design_mut();
                        d.most_played = !d.most_played;
                    })),
            )
            .child(
                row("addons.canvas.chart")
                    .child(chip("addons.canvas.none", d.chart == Chart::Off, |r| {
                        set_chart(r, Chart::Off)
                    }))
                    .child(chip("addons.canvas.hours", d.chart == Chart::Hours, |r| {
                        set_chart(r, Chart::Hours)
                    }))
                    .child(chip(
                        "addons.canvas.install_chart",
                        d.chart == Chart::Installed,
                        |r| set_chart(r, Chart::Installed),
                    )),
            );
        if r.layout == Layout::Panel {
            let mut blocks = h_flex().gap_1().flex_wrap();
            for (b, key) in [
                (Block::Summary, "addons.canvas.summary"),
                (Block::Covers, "addons.canvas.covers"),
                (Block::Hero, "addons.canvas.hero"),
            ] {
                let button = Button::new(key)
                    .small()
                    .rounded(CAPSULE_RADIUS)
                    .tab_stop(true)
                    .label(t(key));
                let enabled = d.blocks.contains(&b);
                let button = if enabled {
                    button.outline().icon(IconName::Check)
                } else {
                    button.ghost()
                };
                blocks = blocks.child(
                    button
                        .disabled(self.busy || enabled && d.blocks.len() == 1)
                        .on_click(cx.listener(move |s, _, _, cx| {
                            s.revise(
                                |r| {
                                    let d = r.design_mut();
                                    d.toggle_block(b);
                                    if !d.blocks.contains(&Block::Summary) {
                                        d.chart = Chart::Off;
                                    }
                                },
                                cx,
                            )
                        })),
                );
            }
            form = form.child(blocks);
        }
        form = form
            .child(
                h_flex()
                    .gap_1()
                    .flex_wrap()
                    .child(chip("addons.canvas.shelf", d.shelf, |r| {
                        let d = r.design_mut();
                        d.shelf = !d.shelf;
                    }))
                    .child(chip("settings.addons.workshop.public", r.public, |r| {
                        r.public = !r.public
                    })),
            )
            .child(
                div()
                    .text_xs()
                    .whitespace_normal()
                    .text_color(c.muted)
                    .child(t("settings.addons.perm.library_read")),
            );
        if d.shelf {
            form = form.child(
                div()
                    .text_xs()
                    .whitespace_normal()
                    .text_color(c.muted)
                    .child(t("addons.canvas.shelf_limit")),
            );
        }
        form.into_any_element()
    }
}
fn toggle_time(r: &mut Recipe, time: Time) {
    r.unplayed = false;
    let d = r.design_mut();
    d.time = if d.time == time { Time::Any } else { time };
}
fn set_chart(r: &mut Recipe, chart: Chart) {
    let panel = r.layout == Layout::Panel;
    let d = r.design_mut();
    d.chart = chart;
    if panel && chart != Chart::Off && !d.blocks.contains(&Block::Summary) {
        d.toggle_block(Block::Summary);
    }
}
