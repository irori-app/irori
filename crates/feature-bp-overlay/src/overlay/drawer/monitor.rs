//! Rolling history shared by the panel, live preview and Performance tab.
use super::{DrawerPane, DrawerTab, OverlayDrawerView};
use gpui_kit::component::{StyledExt as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, Context, IntoElement, ParentElement as _, Styled as _, Window, div, rems,
};
use irori_services_media_tuning::performance::{FrameReading, Reading, SystemSample};
use irori_settings_schema::settings::{NativeHud, PanelColor, PanelStyle};
use irori_ui_bigpicture::{Colors, performance};
use std::collections::VecDeque;
const LENGTH: usize = 24;
#[derive(Default, Clone)]
pub(super) struct History {
    loads: VecDeque<[Option<u64>; 3]>,
    frames: Option<FrameReading>,
    trace: VecDeque<f32>,
}
impl History {
    pub(super) fn push(&mut self, s: &Reading) {
        if self.loads.len() == LENGTH {
            self.loads.pop_front();
        }
        self.loads
            .push_back([s.system.cpu, s.system.gpu, s.system.ram]);
        if self.frames.map(|f| f.source) != s.frames.map(|f| f.source) {
            self.trace.clear();
        }
        if let Some(f) = s.frames {
            if self.trace.len() == LENGTH {
                self.trace.pop_front();
            }
            self.trace.push_back(f.ms)
        }
        self.frames = s.frames;
    }

    pub(super) fn card(&self, options: NativeHud, s: &SystemSample, c: Colors) -> AnyElement {
        let detail = options.style == PanelStyle::Full;
        let fps = options.style == PanelStyle::Fps;
        let graph = options.style == PanelStyle::Graph || detail;
        let accent = match options.color {
            PanelColor::Green => c.green,
            PanelColor::White => gpui_kit::white(),
            PanelColor::Theme => c.primary,
        };
        let (ink, base) = match options.color {
            PanelColor::Theme => (c.foreground, c.background),
            _ => (accent, gpui_kit::black()),
        };
        let mut line = h_flex()
            .w_full()
            .gap_2()
            .items_baseline()
            .child(
                div()
                    .text_size(rems(1.6))
                    .font_bold()
                    .text_color(accent)
                    .child(
                        self.frames
                            .map_or_else(|| "—".to_owned(), |f| format!("{:.0}", f.fps)),
                    ),
            )
            .child("FPS");
        if let Some(f) = self.frames
            && !fps
        {
            line = line.child(div().flex_1()).child(format!("{:.1} ms", f.ms));
            if let Some(low) = f.low {
                line = line.child(div().text_color(accent).child(format!("1% ↓ {low:.0}")))
            }
        }
        let mut body = v_flex()
            .w_full()
            .flex_shrink_0()
            .gap_1p5()
            .rounded(rems(0.85))
            .bg(base.opacity(f32::from(options.opacity.min(100)) / 100.))
            .px_3()
            .py_2()
            .text_sm()
            .font_semibold()
            .text_color(ink)
            .child(line);
        if graph && !self.trace.is_empty() {
            let max = self.trace.iter().copied().fold(20.0f32, f32::max);
            body = body.child(
                h_flex()
                    .w_full()
                    .h(rems(1.25))
                    .items_end()
                    .gap(rems(0.14))
                    .children(
                        (self.trace.len()..LENGTH)
                            .map(|_| div().flex_1().h(rems(0.12)).bg(ink.opacity(0.2))),
                    )
                    .children(self.trace.iter().map(|ms| {
                        div()
                            .flex_1()
                            .rounded(rems(0.12))
                            .h(rems(0.12 + 1.13 * ms / max))
                            .bg(accent.opacity(0.86))
                    })),
            );
        }
        if detail || options.style == PanelStyle::Compact {
            let values = [("CPU", s.cpu), ("GPU", s.gpu), ("RAM", s.ram)];
            body = body.child(
                h_flex().justify_between().children(
                    values
                        .into_iter()
                        .filter_map(|(name, v)| Some(div().child(format!("{name}  {}%", v?)))),
                ),
            );
        }
        if detail {
            let values = [
                ("CPU", s.cpu_celsius, "°C"),
                ("GPU", s.gpu_celsius, "°C"),
                ("VRAM", s.vram, "%"),
                ("GPU", s.gpu_watts, " W"),
            ];
            body = body.child(h_flex().gap_2().flex_wrap().text_xs().children(
                values.into_iter().filter_map(|(name, v, unit)| {
                    Some(div().child(format!("{name} {}{unit}", v?)))
                }),
            ));
        }
        if graph && let Some(f) = self.frames {
            body = body.child(
                div()
                    .text_xs()
                    .text_color(ink.opacity(0.83))
                    .child(f.source),
            );
        }
        body.into_any_element()
    }
}
impl OverlayDrawerView {
    pub(super) fn reset_samples(&mut self) {
        self.history = Default::default();
        let adapters = std::mem::take(&mut self.sample.adapters);
        self.sample = SystemSample {
            adapters,
            ..Default::default()
        };
    }

    pub(super) fn reconcile_monitor(&mut self, cx: &mut Context<Self>) {
        let visible = matches!(
            self.stack.current(),
            DrawerPane::Root(DrawerTab::Performance) | DrawerPane::NativePanel
        ) && !super::panel::settings(&self.game_id, cx).compatibility;
        super::native::watch(self, visible, cx);
    }
    pub(super) fn instrument_strip(
        &self,
        short: bool,
        c: Colors,
        window: &Window,
        cx: &App,
    ) -> Option<AnyElement> {
        let s = &self.sample;
        let mut metrics = Vec::new();
        for (ix, (name, value, color, temp)) in [
            ("CPU", s.cpu, c.primary, s.cpu_celsius),
            ("GPU", s.gpu, c.green, s.gpu_celsius),
            ("RAM", s.ram, c.blue, None),
        ]
        .into_iter()
        .enumerate()
        {
            let Some(percent) = value else { continue };
            let bars = self.history.loads.iter().map(|values| {
                let h = values
                    .get(ix)
                    .copied()
                    .flatten()
                    .map_or(0., |n| 0.12 + 1.13 * n.min(100) as f32 / 100.);
                div()
                    .flex_1()
                    .rounded_full()
                    .bg(color.opacity(0.84))
                    .h(rems(h))
            });
            let trace = h_flex()
                .items_end()
                .w_full()
                .gap(rems(0.11))
                .h(rems(1.25))
                .children(
                    (self.history.loads.len()..LENGTH)
                        .map(|_| div().flex_1().h(rems(0.08)).bg(c.foreground.opacity(0.12))),
                )
                .children(bars);
            metrics.push(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .p_2p5()
                    .gap_1()
                    .rounded(rems(0.85))
                    .bg(color.opacity(0.09))
                    .border_1()
                    .border_color(color.opacity(0.16))
                    .child(
                        h_flex()
                            .justify_between()
                            .text_sm()
                            .font_semibold()
                            .text_color(color)
                            .child(name)
                            .children(temp.map(|t| div().text_xs().child(format!("{t}°C")))),
                    )
                    .child(
                        div()
                            .text_size(rems(if short { 1.2 } else { 1.55 }))
                            .font_bold()
                            .child(format!("{percent}%")),
                    )
                    .children((!short).then_some(trace)),
            );
        }
        let mut facts = Vec::new();
        let mut rate = Vec::new();
        if let Some(FrameReading {
            fps,
            low,
            ms,
            source,
        }) = self.history.frames
        {
            rate.push(format!("{fps:.0} FPS   ·   {ms:.1} ms"));
            if let Some(low) = low {
                rate.push(format!("1% ↓  {low:.0} FPS"))
            }
            rate.push(source.to_string());
        }
        if let Some(n) = s.vram {
            facts.push(format!("VRAM  {n}%"))
        }
        if let Some(n) = s.gpu_watts {
            facts.push(format!("GPU  {n} W"))
        }
        if let Some(hz) = performance::display_hz(window, cx) {
            facts.push(format!("{hz} Hz"))
        }
        if metrics.is_empty() && facts.is_empty() && rate.is_empty() {
            return None;
        }
        Some(
            v_flex()
                .flex_shrink_0()
                .gap_2()
                .children(
                    (!metrics.is_empty()).then(|| h_flex().gap_2().w_full().children(metrics)),
                )
                .children((!rate.is_empty()).then(|| {
                    h_flex()
                        .w_full()
                        .px_2()
                        .gap_2()
                        .justify_between()
                        .flex_wrap()
                        .font_semibold()
                        .text_sm()
                        .text_color(c.foreground)
                        .children(rate.into_iter().map(|s| div().child(s)))
                }))
                .children((!facts.is_empty()).then(|| {
                    h_flex()
                        .flex_wrap()
                        .gap_2()
                        .text_sm()
                        .font_semibold()
                        .text_color(c.muted_foreground)
                        .children(facts.into_iter().map(|s| div().px_2().child(s)))
                }))
                .into_any_element(),
        )
    }
}
