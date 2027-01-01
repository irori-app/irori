//! Side-by-side authoring and immediate previews. Only the synthetic library is visible.
use super::*;
use dx::visual::{Block, Chart};
use gpui_kit::{
    StatefulInteractiveElement as _,
    component::{Icon, StyledExt as _},
};
use irori_ui::style::KeyboardFocusable as _;
use web::Example;
type Drag = irori_ui::components::DraggedItem<Studio>;

impl Studio {
    pub(super) fn canvas(&self, cx: &mut Context<Self>) -> AnyElement {
        let r = &self.recipe;
        let c = UiColors::of(cx);
        let label = if r.title.trim().is_empty() {
            t("settings.addons.workshop.first")
        } else {
            r.title.clone().into()
        };
        let names = r.preview();
        let surface = |key: &'static str| {
            v_flex()
                .w_full()
                .min_w_0()
                .p_2()
                .rounded_lg()
                .bg(c.secondary)
                .gap_2()
                .child(div().text_xs().text_color(c.muted).child(format!(
                    "{} · {}",
                    t("settings.addons.workshop.preview"),
                    t(key)
                )))
        };
        let mut desktop = surface("settings.addons.target.desktop");
        let mut screen = surface("settings.addons.target.bigpicture");
        if r.layout == Layout::Badge {
            desktop = desktop
                .child(div().text_lg().child("Aurora"))
                .child(Pill::neutral(label.clone()));
        } else if r.source.is_some() {
            desktop = desktop
                .child(div().font_semibold().truncate().child(label.clone()))
                .child(self.web_preview(cx));
        } else {
            let design = r.design.clone().unwrap_or_default();
            desktop = desktop.child(div().font_semibold().truncate().child(format!(
                "{} · {}",
                label,
                names.len()
            )));
            if names.is_empty() && r.layout == Layout::Collection {
                desktop = desktop.child(
                    div()
                        .text_sm()
                        .whitespace_normal()
                        .child(t("addons.canvas.empty")),
                );
            }
            if r.layout == Layout::Panel {
                desktop = desktop.child(
                    div()
                        .text_xs()
                        .text_color(c.muted)
                        .child(t("addons.canvas.compose")),
                );
                for (i, block) in design.blocks.iter().enumerate() {
                    desktop = desktop.child(self.block(*block, i, design.blocks.len(), &names, cx));
                }
            } else {
                desktop =
                    desktop.child(div().text_sm().whitespace_normal().child(names.join(" · ")));
                let series = r.preview_series();
                if !series.is_empty() {
                    desktop = desktop.child(self.series(&series, cx));
                }
            }
            screen = screen
                .child(div().font_semibold().truncate().child(label))
                .child(
                    div()
                        .opacity(if design.shelf { 1. } else { 0.48 })
                        .child(covers(&names, 5, cx)),
                );
            if !design.shelf {
                screen = screen.child(
                    div()
                        .text_xs()
                        .text_color(c.muted)
                        .whitespace_normal()
                        .child(t("addons.canvas.shelf_off")),
                );
            }
        }
        if !matches!(r.layout, Layout::Collection | Layout::Panel) {
            screen = screen.child(
                div()
                    .text_sm()
                    .text_color(c.muted)
                    .child(t("addons.canvas.desktop_only")),
            );
        }
        v_flex()
            .flex_1()
            .min_w(rems(15.))
            .gap_2()
            .child(desktop)
            .child(screen)
            .into_any_element()
    }

    fn series(&self, series: &[u16], cx: &App) -> AnyElement {
        let caption = match self.recipe.design.as_ref().map(|d| d.chart) {
            Some(Chart::Hours) => "0 · <1h · 1–5h · 5h+",
            Some(Chart::Installed) => "✓ · ×",
            _ => "",
        };
        v_flex()
            .w_full()
            .gap_1()
            .child(
                div()
                    .text_xs()
                    .text_color(UiColors::of(cx).muted)
                    .child(caption),
            )
            .child(crate::slot_host::bars(series, cx))
            .into_any_element()
    }

    fn web_preview(&self, cx: &App) -> AnyElement {
        let c = UiColors::of(cx);
        let text = div().whitespace_normal();
        match &self.wires.example {
            Example::Waiting => text
                .text_sm()
                .child(t("shell.addons.slot.loading"))
                .into_any_element(),
            Example::Text(value) => text.text_lg().child(value.clone()).into_any_element(),
            Example::Chart(series) => crate::slot_host::bars(series, cx),
            Example::Progress(n) => v_flex()
                .gap_1()
                .w_full()
                .child(format!("{:.0}%", 100. * n))
                .child(
                    div().w_full().rounded_full().bg(c.muted_bg).child(
                        div()
                            .h(rems(0.45))
                            .rounded_full()
                            .bg(c.primary)
                            .w(gpui_kit::relative(*n)),
                    ),
                )
                .into_any_element(),
            Example::Missing => text
                .text_sm()
                .text_color(c.danger)
                .child(t("addons.canvas.no_data"))
                .into_any_element(),
        }
    }

    fn block(
        &self,
        block: Block,
        i: usize,
        count: usize,
        names: &[&'static str],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let accent = c.primary;
        let (key, widget) = match block {
            Block::Summary => {
                let key = "addons.canvas.summary";
                let mut summary =
                    v_flex()
                        .gap_1()
                        .w_full()
                        .child(div().text_sm().truncate().child(format!(
                            "{} · {}",
                            t(key),
                            names.len()
                        )));
                let series = self.recipe.preview_series();
                if !series.is_empty() {
                    summary = summary.child(self.series(&series, cx));
                }
                (key, summary.into_any_element())
            }
            Block::Covers => ("addons.canvas.covers", covers(names, 3, cx)),
            Block::Hero => ("addons.canvas.hero", covers(names, 1, cx)),
        };
        let arrow = |up: bool| {
            let (label, icon, to) = if up {
                ("addons.canvas.up", IconName::ChevronUp, i.saturating_sub(1))
            } else {
                ("addons.canvas.down", IconName::ChevronDown, i + 1)
            };
            Button::new(ElementId::Name(format!("move-{i}-{up}").into()))
                .xsmall()
                .ghost()
                .tab_stop(true)
                .icon(icon)
                .tooltip(t(label))
                .disabled(self.busy || i == to || to >= count)
                .on_click(cx.listener(move |s, _, _, cx| {
                    s.revise(|r| r.design_mut().move_block(i, to), cx)
                }))
        };
        let drag = Drag::new(i.to_string(), t(key));
        // Keep focus on the moved block when its position changes.
        let id = format!("studio-block-{block:?}");
        h_flex()
            .id(ElementId::Name(id.clone().into()))
            .debug_selector(move || id.clone())
            .keyboard_focusable(cx)
            .aria_label(t(key))
            .on_key_down(cx.listener(move |s, e: &gpui_kit::KeyDownEvent, _, cx| {
                if s.busy || e.keystroke.modifiers.modified() {
                    return;
                }
                let to = match e.keystroke.key.as_str() {
                    "up" if i > 0 => i - 1,
                    "down" if i + 1 < count => i + 1,
                    _ => return,
                };
                s.revise(|r| r.design_mut().move_block(i, to), cx);
                cx.stop_propagation();
            }))
            .gap_1()
            .p_1()
            .bg(c.muted_bg)
            .rounded_lg()
            .w_full()
            .child(
                Icon::new(IconName::GripVertical)
                    .small()
                    .text_color(c.muted),
            )
            .child(div().flex_1().min_w_0().child(widget))
            .child(v_flex().child(arrow(true)).child(arrow(false)))
            .on_drag(drag, |d, _, _, cx| cx.new(|_| d.clone()))
            .drag_over::<Drag>(move |s, _, _, _| s.bg(accent.opacity(0.25)))
            .on_drop(cx.listener(move |s, drag: &Drag, _, cx| {
                if !s.busy
                    && let Ok(from) = drag.id.parse::<usize>()
                {
                    s.revise(|r| r.design_mut().move_block(from, i), cx);
                    cx.stop_propagation();
                }
            }))
            .into_any_element()
    }
}
fn covers(names: &[&'static str], limit: usize, cx: &App) -> AnyElement {
    let c = UiColors::of(cx);
    let mut row = h_flex().w_full().gap_1();
    if names.is_empty() {
        return row
            .child(div().text_sm().child(t("addons.canvas.empty")))
            .into_any_element();
    }
    for title in names.iter().take(limit) {
        let (symbol, accent) = match *title {
            "Solstice" => (IconName::Sun, c.warning),
            "Vale Verde" => (IconName::Mountain, c.success),
            "Bruma" => (IconName::Cloud, c.muted),
            "Cobalt" => (IconName::Orbit, c.info),
            _ => (IconName::Sparkles, c.primary),
        };
        row = row.child(
            v_flex()
                .flex_1()
                .min_w_0()
                .rounded_lg()
                .bg(c.secondary)
                .p_1()
                .gap_1()
                .items_center()
                .child(irori_ui::surface::icon_halo(
                    symbol,
                    accent,
                    rems(if limit == 1 { 2.5 } else { 1.6 }),
                    cx,
                ))
                .child(
                    div()
                        .w_full()
                        .text_center()
                        .text_xs()
                        .truncate()
                        .child(*title),
                ),
        );
    }
    row.into_any_element()
}
