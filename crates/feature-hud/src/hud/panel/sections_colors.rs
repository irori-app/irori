//! Color palette swatch triggers and color section renderer for HudPanel.

use gpui_kit::assets::IconName;
use gpui_kit::component::input::Input;
use gpui_kit::component::popover::Popover;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{
    ActiveTheme as _, Selectable, Sizable as _, Size, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Anchor, AnyElement, App, Context, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, RenderOnce, SharedString, StatefulInteractiveElement as _, Styled as _,
    Window, div, rems, rgb,
};
use irori_settings_schema::{
    HudColorPalette, ThemeHudColors,
    hud::{DEFAULT_FPS_COLOR_HIGH, DEFAULT_FPS_COLOR_LOW},
};
use irori_ui::components::{CapsuleBtn, Pill, PillTone, SectionCard, capsule_input_shell};
use irori_ui::i18n::t;
use irori_ui::surface::surface_inset;
use irori_ui::theme::UiColors;

use super::HudPanel;
use super::helpers::{
    ColorSlot, choice_button, hex_hsla, info_button, metric_switch_row, palette_dots,
    reset_icon_btn,
};

const PALETTE_SPECS: [(&str, &str, HudColorPalette, usize); 4] = [
    (
        "hud-palette-default",
        "settings.hud.palette.mangohud_default",
        HudColorPalette::MangoHudDefault,
        0,
    ),
    (
        "hud-palette-sync",
        "settings.hud.palette.sync_irori_theme",
        HudColorPalette::SyncIroriTheme,
        1,
    ),
    (
        "hud-palette-monochrome",
        "settings.hud.palette.monochrome",
        HudColorPalette::Monochrome,
        2,
    ),
    (
        "hud-palette-custom",
        "settings.hud.palette.custom",
        HudColorPalette::Custom,
        3,
    ),
];

/// Clickable swatch + slot label trigger for the HUD color wheel popover so
/// clicking either the swatch or the name opens the picker.
#[derive(IntoElement)]
struct ColorTileTrigger {
    id: SharedString,
    color: Hsla,
    label: SharedString,
    tooltip: SharedString,
    selected: bool,
}

impl Selectable for ColorTileTrigger {
    fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    fn is_selected(&self) -> bool {
        self.selected
    }
}

impl RenderOnce for ColorTileTrigger {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let th = cx.theme();
        let (border, hover_fg, tip) = (
            if self.selected { th.ring } else { th.border },
            th.foreground,
            self.tooltip,
        );
        h_flex()
            .id(self.id)
            .w_full()
            .min_w_0()
            .items_center()
            .gap_2()
            .cursor_pointer()
            .tooltip(move |w, cx| Tooltip::new(tip.clone()).build(w, cx))
            .child(
                div()
                    .size(rems(1.15))
                    .flex_shrink_0()
                    .rounded(rems(0.3))
                    .bg(self.color)
                    .when(self.selected, |d| d.border_2())
                    .when(!self.selected, |d| d.border_1())
                    .border_color(border)
                    .hover(move |s| s.border_color(hover_fg)),
            )
            .child(
                div()
                    .text_xs()
                    .font_medium()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(self.label),
            )
    }
}

impl HudPanel {
    pub(super) fn render_color_tile(
        &self,
        slot: ColorSlot,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let c = UiColors::of(cx);
        let p = self.active_mangohud();
        let wheel = self.color_wheel.clone();
        let popover = Popover::new(slot.dom_id("popover-"))
            .appearance(false)
            .anchor(Anchor::TopLeft)
            .open(self.open_color_slot == Some(slot))
            .trigger(ColorTileTrigger {
                id: slot.dom_id("trigger-"),
                color: hex_hsla(slot.get(&p.custom_colors), slot.fallback()),
                label: slot.label(),
                tooltip: slot.tip(),
                selected: false,
            })
            .on_open_change(cx.listener(move |this, open: &bool, w, cx| {
                this.on_color_popover_change(slot, *open, w, cx);
            }))
            .content(move |_, _, cx| irori_ui::surface::popover_frame(wheel.clone(), cx));

        let hex_prefix = div()
            .text_xs()
            .font_family(cx.theme().mono_font_family.clone())
            .text_color(c.muted)
            .child("#");
        let hex_input = capsule_input_shell(cx).w(rems(5.8)).child(
            Input::new(&self.color_inputs[slot as usize])
                .appearance(false)
                .small()
                .prefix(hex_prefix),
        );

        h_flex()
            .id(slot.dom_id(""))
            .flex_1()
            .min_w(rems(10.))
            .gap_2()
            .items_center()
            .child(div().flex_1().min_w_0().child(popover))
            .child(hex_input)
    }

    fn render_custom_palette(&self, cx: &mut Context<Self>) -> AnyElement {
        let c = UiColors::of(cx);
        let mono_font = cx.theme().mono_font_family.clone();
        let (grade_text, grade_tone) = if self.display.wcag_ratio >= 7.0 {
            (SharedString::new_static("AAA"), PillTone::Success)
        } else if self.display.wcag_ratio >= 4.5 {
            (SharedString::new_static("AA"), PillTone::Success)
        } else {
            (
                t("settings.hud.color.contrast_low_badge"),
                PillTone::Warning,
            )
        };
        let tile_pair = |a: ColorSlot, b: ColorSlot, cx: &mut Context<Self>| {
            h_flex()
                .w_full()
                .flex_wrap()
                .gap_x_4()
                .gap_y_2()
                .child(self.render_color_tile(a, cx))
                .child(self.render_color_tile(b, cx))
        };

        let group_title = |key| {
            div()
                .text_xs()
                .font_semibold()
                .text_color(c.muted)
                .child(t(key))
        };
        let wcag_badge = div()
            .id("hud-wcag-badge")
            .when_some(self.display.low_contrast_notice.clone(), |d, note| {
                d.tooltip(move |w, cx| Tooltip::new(note.clone()).build(w, cx))
            })
            .child(Pill::tonal(grade_text, grade_tone));
        let wcag_cluster = h_flex()
            .items_center()
            .gap_1p5()
            .child(
                div()
                    .text_xs()
                    .text_color(c.muted)
                    .child(t("settings.hud.color.contrast_label")),
            )
            .child(
                div()
                    .text_xs()
                    .font_family(mono_font)
                    .font_semibold()
                    .child(format!("{:.1}:1", self.display.wcag_ratio)),
            )
            .child(wcag_badge);
        let surface_header = h_flex()
            .w_full()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_2()
            .child(group_title("settings.hud.color.group_surface"))
            .child(wcag_cluster);
        let metrics_rows = [
            (ColorSlot::Gpu, ColorSlot::Cpu),
            (ColorSlot::Vram, ColorSlot::Ram),
            (ColorSlot::Engine, ColorSlot::Frametime),
            (ColorSlot::Battery, ColorSlot::Wine),
        ]
        .map(|(a, b)| tile_pair(a, b, cx));

        v_flex()
            .w_full()
            .bg(c.bg.opacity(0.35))
            .px_4()
            .py_3p5()
            .gap_3p5()
            .child(
                v_flex()
                    .w_full()
                    .gap_2()
                    .child(surface_header)
                    .child(tile_pair(ColorSlot::Background, ColorSlot::Text, cx)),
            )
            .child(
                v_flex()
                    .w_full()
                    .pt_2p5()
                    .border_t_1()
                    .border_color(c.hairline)
                    .gap_2()
                    .child(group_title("settings.hud.color.group_metrics"))
                    .child(v_flex().w_full().gap_2p5().children(metrics_rows)),
            )
            .into_any_element()
    }

    fn render_fps_thresholds(&self, cx: &mut Context<Self>) -> AnyElement {
        let c = UiColors::of(cx);
        let mono = cx.theme().mono_font_family.clone();
        let p = self.active_mangohud();
        let (lo, hi) = p.effective_fps_color_thresholds();
        let band = |hex: u32| {
            h_flex()
                .items_center()
                .gap_1p5()
                .child(div().size(rems(0.55)).rounded_full().bg(rgb(hex)))
        };
        let dim = |text: SharedString| div().text_xs().text_color(c.muted).child(text);
        let num_in = |st| {
            capsule_input_shell(cx)
                .w_16()
                .child(Input::new(st).appearance(false).small())
        };
        let bands = h_flex()
            .flex_wrap()
            .items_center()
            .gap_x_4()
            .gap_y_2()
            .child(
                band(0xB22222)
                    .child(dim("<=".into()))
                    .child(num_in(&self.fps_threshold_low_input))
                    .child(dim("FPS".into())),
            )
            .child(
                band(0xFDFD09)
                    .child(
                        div()
                            .text_xs()
                            .font_family(mono.clone())
                            .text_color(c.muted)
                            .child((lo + 1).to_string()),
                    )
                    .child(dim(t("settings.hud.fps_color_change.to")))
                    .child(num_in(&self.fps_threshold_high_input))
                    .child(dim("FPS".into())),
            )
            .child(
                band(0x39F900)
                    .child(dim(">".into()))
                    .child(
                        div()
                            .text_xs()
                            .font_family(mono)
                            .font_semibold()
                            .child(hi.to_string()),
                    )
                    .child(dim("FPS".into())),
            );

        let preset_specs = [
            ("hud-fps-threshold-30-60", "30 / 60", 30, 60),
            ("hud-fps-threshold-60-120", "60 / 120", 60, 120),
        ];
        let presets = h_flex()
            .items_center()
            .gap_1p5()
            .flex_shrink_0()
            .children(preset_specs.map(|(id, lbl, a, b)| {
                choice_button(
                    id,
                    SharedString::new_static(lbl),
                    lo == a && hi == b,
                    cx.listener(move |this, _, w, cx| {
                        this.edit_mangohud(w, cx, |p| p.set_fps_color_thresholds(a, b));
                    }),
                    cx,
                )
            }))
            .child(reset_icon_btn(
                "hud-fps-threshold-reset",
                t("settings.hud.fps_color_change.reset"),
                lo == DEFAULT_FPS_COLOR_LOW && hi == DEFAULT_FPS_COLOR_HIGH,
                cx.listener(|this, _, w, cx| {
                    this.edit_mangohud(w, cx, |p| {
                        p.set_fps_color_thresholds(DEFAULT_FPS_COLOR_LOW, DEFAULT_FPS_COLOR_HIGH);
                    });
                }),
            ));

        let detail = p.fps_color_change.then(|| {
            let box_el = surface_inset(cx)
                .flex()
                .w_full()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap_3()
                .px_3()
                .py_2()
                .child(bands)
                .child(presets);
            div().w_full().px_4().pb_3().child(box_el)
        });

        v_flex()
            .w_full()
            .child(metric_switch_row(
                "hud-fps-color-change",
                "hud-fps-color-change-tip",
                t("settings.hud.fps_color_change.label"),
                self.display.fps_threshold_summary.clone(),
                p.fps_color_change,
                false,
                cx.listener(|this, on: &bool, w, cx| {
                    this.edit_mangohud(w, cx, |p| p.fps_color_change = *on)
                }),
            ))
            .children(detail)
            .into_any_element()
    }

    pub(super) fn stop_color_guide(&mut self, cx: &mut Context<Self>) {
        if self.color_guide.take().is_some() {
            self.preview.update(cx, |p, cx| {
                p.guide_colors = false;
                cx.notify()
            });
            cx.notify();
        }
    }
    fn select_palette(&mut self, palette: HudColorPalette, w: &mut Window, cx: &mut Context<Self>) {
        self.preview.update(cx, |p, cx| p.try_palette(None, cx));
        if self.active_mangohud().palette != palette {
            self.edit_mangohud(w, cx, |p| p.palette = palette);
        }
        if palette == HudColorPalette::Custom {
            self.palette_open = false;
            self.preview.update(cx, |p, cx| {
                p.guide_colors = true;
                cx.notify();
            });
            self.color_guide = Some(cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(5))
                    .await;
                if let Some(panel) = this.upgrade() {
                    panel.update(cx, |p, cx| p.stop_color_guide(cx));
                }
            }));
        }
        cx.notify();
    }
    pub(super) fn studio_colors(&self, cx: &mut Context<Self>) -> AnyElement {
        use gpui_kit::component::Icon;
        use irori_ui::style::KeyboardFocusable as _;
        let c = UiColors::of(cx);
        let p = self.active_mangohud();
        let custom = p.palette == HudColorPalette::Custom;
        let mut grid = v_flex().w_full().gap_1p5();
        for pair in PALETTE_SPECS.chunks_exact(2) {
            let mut line = h_flex().w_full().gap_1p5();
            for &(id, key, palette, idx) in pair {
                let selected = p.palette == palette;
                let colors = self.display.palette_dots[idx];
                let label = t(key);
                let sample = |name: &'static str, value: &'static str, color: Hsla| {
                    h_flex()
                        .w_full()
                        .justify_between()
                        .text_color(color)
                        .child(name)
                        .child(value)
                };
                let tile = v_flex()
                    .id(id)
                    .debug_selector(move || id.into())
                    .flex_1()
                    .min_w_0()
                    .p_1()
                    .gap_1()
                    .rounded_lg()
                    .cursor_pointer()
                    .keyboard_focusable(cx)
                    .border_1()
                    .border_color(if selected { c.primary } else { c.hairline })
                    .bg(if selected {
                        c.primary.opacity(0.11)
                    } else {
                        c.bg.opacity(0.45)
                    })
                    .hover(move |s| s.border_color(c.primary))
                    .child(
                        v_flex()
                            .w_full()
                            .bg(c.bg)
                            .rounded_md()
                            .px_2()
                            .py_1()
                            .font_family(cx.theme().mono_font_family.clone())
                            .text_xs()
                            .font_semibold()
                            .child(sample("GPU", "62%", colors[0]))
                            .child(sample("CPU", "15%", colors[1])),
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_center()
                            .gap_1()
                            .text_xs()
                            .text_color(if selected { c.primary } else { c.fg })
                            .when(palette == HudColorPalette::Custom, |v| {
                                v.child(Icon::new(IconName::Pencil).xsmall())
                            })
                            .child(div().min_w_0().truncate().child(label.clone()))
                            .when(selected, |v| v.child(Icon::new(IconName::Check).xsmall())),
                    )
                    .tooltip(move |w, cx| Tooltip::new(label.clone()).build(w, cx))
                    .on_hover(cx.listener(move |this, hover: &bool, _, cx| {
                        let active = *hover && this.palette_open;
                        this.preview.update(cx, |p, cx| {
                            if active || p.inspect_palette == Some(palette) {
                                p.try_palette(active.then_some(palette), cx)
                            }
                        });
                    }))
                    .on_click(
                        cx.listener(move |this, _, w, cx| this.select_palette(palette, w, cx)),
                    );
                line = line.child(tile);
            }
            grid = grid.child(line);
        }
        v_flex()
            .w_full()
            .gap_2()
            .child(
                h_flex()
                    .items_center()
                    .justify_between()
                    .text_sm()
                    .font_semibold()
                    .min_h(rems(1.8))
                    .child(t("settings.hud.palette.label"))
                    .when(custom, |v| {
                        v.child(reset_icon_btn(
                            "hud-colors-reset-all",
                            t("settings.hud.color.reset_all"),
                            p.custom_colors == ThemeHudColors::default()
                                && p.value_colors.is_empty(),
                            cx.listener(|this, _, w, cx| this.reset_custom_colors(w, cx)),
                        ))
                    }),
            )
            .child(grid)
            .child(
                div()
                    .text_xs()
                    .text_color(c.muted)
                    .child(t("settings.hud.palette.guide")),
            )
            .child(
                div()
                    .border_t_1()
                    .border_color(c.hairline)
                    .when(!self.next_layout(cx), |v| {
                        v.child(self.render_fps_thresholds(cx))
                    }),
            )
            .into_any_element()
    }
    pub(super) fn render_colors_section(&self, cx: &mut Context<Self>) -> AnyElement {
        let c = UiColors::of(cx);
        let p = self.active_mangohud();

        let title = h_flex()
            .items_center()
            .gap_1()
            .child(
                div()
                    .text_sm()
                    .font_medium()
                    .child(t("settings.hud.palette.label")),
            )
            .child(info_button(
                "hud-palette-info",
                t("settings.hud.palette.help"),
            ));
        let reset_all = (p.palette == HudColorPalette::Custom).then(|| CapsuleBtn {
            size: Size::XSmall,
            icon: Some(IconName::RotateCcw),
            disabled: p.custom_colors == ThemeHudColors::default(),
            on_click: Some(Box::new(
                cx.listener(|this, _, w, cx| this.reset_custom_colors(w, cx)),
            )),
            ..CapsuleBtn::ghost("hud-colors-reset-all", t("settings.hud.color.reset_all"))
        });
        let header = h_flex()
            .w_full()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_3()
            .child(title)
            .children(reset_all);
        let swatches = PALETTE_SPECS.map(|(id, key, palette, dot_ix)| {
            choice_button(
                id,
                t(key),
                p.palette == palette,
                cx.listener(move |this, _, w, cx| {
                    if palette != HudColorPalette::Custom {
                        this.open_color_slot = None;
                    }
                    this.edit_mangohud(w, cx, |p| p.palette = palette);
                }),
                cx,
            )
            .flex_1()
            .min_w(rems(9.5))
            .child(palette_dots(self.display.palette_dots[dot_ix], c.hairline))
        });
        let palette_row = v_flex()
            .w_full()
            .px_4()
            .py_3()
            .gap_3()
            .child(header)
            .child(h_flex().w_full().flex_wrap().gap_2().children(swatches))
            .into_any_element();

        SectionCard::new()
            .title(t("settings.hud.group.colors"))
            .row(palette_row)
            .opt_row(
                (self.fps_form.is_none() && p.palette == HudColorPalette::Custom)
                    .then(|| self.render_custom_palette(cx)),
            )
            .row(self.render_fps_thresholds(cx))
            .into_any_element()
    }
}
