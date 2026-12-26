//! Window mode, output, render size and sharpness.
use super::{SettingsForm, editor::Editor, parse_dim, row};
use crate::form::wave_card;
use crate::widgets::muted;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::slider::{Slider, SliderEvent, SliderState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Sizable as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, AppContext as _, Context, Div, Entity, IntoElement as _, ParentElement as _,
    SharedString, Styled as _, Subscription, Window, rems,
};
use irori_core::GamescopeSettings;
use irori_services::displays::Display;
use irori_ui::i18n::{t, t_args};

struct Sharpness {
    slider: Entity<SliderState>,
    _events: Subscription,
}

pub(super) fn presets(
    output: bool,
    gs: &GamescopeSettings,
    display: Option<&Display>,
) -> Vec<(SharedString, u32, u32)> {
    let mode = display.and_then(|d| d.current);
    let mut sizes = Vec::new();
    if output {
        if let Some(m) = mode
            && m.width >= 640
            && m.height >= 480
        {
            sizes.push((
                t_args(
                    "settings.gamescope.match_display",
                    &[("display", &format!("{} × {}", m.width, m.height))],
                ),
                m.width,
                m.height,
            ));
        }
    } else {
        let width = parse_dim(&gs.upscale_width)
            .or(mode.map(|m| m.width))
            .unwrap_or(1920);
        let height = parse_dim(&gs.upscale_height)
            .or(mode.map(|m| m.height))
            .unwrap_or(1080);
        for (label, factor) in [
            (t("settings.gamescope.scale_quality"), 0.77),
            (t("settings.gamescope.scale_balanced"), 0.67),
            (t("settings.gamescope.scale_perf"), 0.59),
        ] {
            let size = |value: u32| ((value as f64 * factor / 2.).round() as u32).saturating_mul(2);
            let (w, h) = (size(width).max(640), size(height).max(360));
            sizes.push((format!("{label} · {w} × {h}").into(), w, h));
        }
    }
    for (w, h) in [
        (1280, 720),
        (1280, 800),
        (1600, 900),
        (1920, 1080),
        (2560, 1440),
        (3840, 2160),
    ] {
        if !sizes.iter().any(|(_, x, y)| (*x, *y) == (w, h)) {
            sizes.push((format!("{w} × {h}").into(), w, h));
        }
    }
    sizes
}

impl SettingsForm {
    fn output_choice(&self, gs: &GamescopeSettings, cx: &Context<Self>) -> AnyElement {
        let mut choices = vec![(t("settings.gamescope.auto_short"), String::new())];
        if let Some(report) = self.displays.as_deref() {
            choices.extend(
                report
                    .displays
                    .iter()
                    .filter(|d| d.enabled && !d.connector.is_empty())
                    .map(|d| {
                        let label = d
                            .name
                            .as_deref()
                            .filter(|name| !name.trim().is_empty())
                            .map(|name| format!("{name} ({})", d.connector))
                            .unwrap_or_else(|| d.connector.clone());
                        (label.into(), d.connector.clone())
                    }),
            );
        }
        let current = gs.prefer_output.clone();
        let selected = if current.is_empty() {
            t("settings.gamescope.auto_short")
        } else {
            current.clone().into()
        };
        let form = cx.entity().downgrade();
        let popup = Button::new("gs-output-menu")
            .small()
            .outline()
            .label(selected)
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu, _, _| {
                for (label, connector) in &choices {
                    let form = form.clone();
                    let conn = connector.clone();
                    menu = menu.item(
                        PopupMenuItem::new(label.clone())
                            .checked(conn.eq_ignore_ascii_case(&current))
                            .on_click(move |_, w, cx| {
                                if let Some(form) = form.upgrade() {
                                    form.update(cx, |view, cx| {
                                        view.write_gamescope(
                                            "gamescope.preferOutput",
                                            conn.clone().into(),
                                            w,
                                            cx,
                                        )
                                    });
                                }
                            }),
                    );
                }
                menu
            });
        row(
            t("settings.field.gamescope_prefer_output.label"),
            t("settings.field.gamescope_prefer_output.tip"),
            None,
            popup.into_any_element(),
            cx,
        )
    }

    fn resolution_row(
        &self,
        gs: &GamescopeSettings,
        display: Option<&Display>,
        output: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let (editor, id, edit, tip, w, h) = if output {
            (
                Editor::Output,
                "gs-outres",
                "gs-out-edit",
                t("settings.pair.output_resolution.tip"),
                &gs.upscale_width,
                &gs.upscale_height,
            )
        } else {
            (
                Editor::Game,
                "gs-gameres",
                "gs-game-edit",
                t("settings.pair.game_resolution.tip"),
                &gs.game_width,
                &gs.game_height,
            )
        };
        let auto = t("settings.gamescope.auto_short");
        let label = if w.is_empty() && h.is_empty() {
            auto.clone()
        } else {
            format!(
                "{} × {}",
                if w.is_empty() {
                    auto.as_ref()
                } else {
                    w.as_str()
                },
                if h.is_empty() {
                    auto.as_ref()
                } else {
                    h.as_str()
                }
            )
            .into()
        };
        let selected = (parse_dim(w), parse_dim(h));
        let choices = presets(output, gs, display);
        let form = cx.entity().downgrade();
        let menu = Button::new(id)
            .small()
            .outline()
            .label(label)
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu, _, _| {
                for (label, w, h) in
                    std::iter::once((auto.clone(), 0, 0)).chain(choices.iter().cloned())
                {
                    let form = form.clone();
                    let active = if w == 0 {
                        selected == (None, None)
                    } else {
                        selected == (Some(w), Some(h))
                    };
                    menu = menu.item(PopupMenuItem::new(label).checked(active).on_click(
                        move |_, window, cx| {
                            if let Some(form) = form.upgrade() {
                                let dim =
                                    |n: u32| if n == 0 { String::new() } else { n.to_string() };
                                form.update(cx, |this, cx| {
                                    editor.save(this, &dim(w), &dim(h), window, cx)
                                });
                            }
                        },
                    ));
                }
                menu
            });
        row(
            editor.title(),
            tip,
            None,
            h_flex()
                .items_center()
                .gap_1()
                .child(menu)
                .child(
                    Button::new(edit)
                        .small()
                        .ghost()
                        .icon(IconName::Pencil)
                        .tooltip(t("settings.common.edit"))
                        .accessibility_label(editor.title())
                        .on_click(cx.listener(move |this, _, w, cx| editor.open(this, w, cx))),
                )
                .into_any_element(),
            cx,
        )
    }

    pub(super) fn render_gamescope_scaling_column(
        &self,
        gs: &GamescopeSettings,
        display: Option<&Display>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let rail = self.write_str_rail(
            "gs-win",
            "gamescope.windowType",
            &gs.window_type,
            [
                (
                    "fullscreen".into(),
                    t("settings.option.window_type.fullscreen"),
                    None,
                    false,
                ),
                (
                    "borderless".into(),
                    t("settings.option.window_type.borderless"),
                    None,
                    false,
                ),
                (
                    "windowed".into(),
                    t("settings.option.window_type.windowed"),
                    None,
                    false,
                ),
            ],
            false,
            cx,
        );
        let output = wave_card::card(
            t("settings.gamescope.group_scaling"),
            IconName::Monitor,
            true,
            vec![
                row(
                    t("settings.field.gamescope_window_type.label"),
                    t("settings.field.gamescope_window_type.tip"),
                    None,
                    rail,
                    cx,
                ),
                self.output_choice(gs, cx),
                self.resolution_row(gs, display, true, cx),
            ],
            cx,
        );
        let toggle = Switch::new("gs-upscale-switch")
            .checked(gs.enable_upscaling)
            .tooltip(t("settings.field.gamescope_enable_upscaling.tip"))
            .accessibility_label(t("settings.field.gamescope_enable_upscaling.label"))
            .on_click(cx.listener(|this, checked: &bool, w, cx| {
                this.write_gamescope("gamescope.enableUpscaling", (*checked).into(), w, cx)
            }));
        let mut rows = vec![];
        if gs.enable_upscaling || !gs.game_width.is_empty() || !gs.game_height.is_empty() {
            // Gamescope still receives -w/-h while its filter is off.
            rows.push(self.resolution_row(gs, display, false, cx));
        } else {
            rows.push(
                muted(t("settings.gamescope.stage_native"), cx)
                    .px_4()
                    .py_3()
                    .text_sm()
                    .into_any_element(),
            );
        }
        if gs.enable_upscaling {
            let rail = self.write_str_rail(
                "gs-method",
                "gamescope.upscaleMethod",
                &gs.upscale_method,
                ["fsr", "nis", "integer", "stretch"]
                    .map(|s| (s.into(), super::upscale_short_label(s).into(), None, false)),
                false,
                cx,
            );
            rows.push(row(
                t("settings.field.gamescope_upscale_method.label"),
                t("settings.field.gamescope_upscale_method.tip"),
                None,
                rail,
                cx,
            ));
            if matches!(gs.upscale_method.as_str(), "fsr" | "nis") {
                rows.push(self.sharpness(gs, window, cx));
            }
        }
        let scaling = wave_card::card_with_action(
            t("settings.field.gamescope_enable_upscaling.label"),
            IconName::Scaling,
            true,
            rows,
            Some(toggle.into_any_element()),
            cx,
        );
        v_flex()
            .w_full()
            .min_w_0()
            .gap_4()
            .child(output)
            .child(scaling)
    }

    fn sharpness(
        &self,
        gs: &GamescopeSettings,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let saved = gs.sharpness.trim().parse::<u8>().ok().map(|v| v.min(20));
        let owner = cx.entity().downgrade();
        let state = window.use_keyed_state(
            ("gs-sharpness", usize::from(saved.unwrap_or(21))),
            cx,
            |w, cx| {
                let slider = cx.new(|_| {
                    SliderState::new()
                        .min(0.)
                        .max(20.)
                        .step(1.)
                        .default_value(f32::from(saved.unwrap_or(5)))
                });
                let events =
                    cx.subscribe_in(&slider, w, move |_, _, event: &SliderEvent, w, cx| {
                        if let SliderEvent::Release(v) = event
                            && let Some(view) = owner.upgrade()
                        {
                            view.update(cx, |this, cx| {
                                this.write(
                                    "gamescope.sharpness",
                                    v.start().round().to_string().into(),
                                    w,
                                    cx,
                                )
                            });
                        }
                        cx.notify();
                    });
                Sharpness {
                    slider,
                    _events: events,
                }
            },
        );
        let slider = &state.read(cx).slider;
        let current = slider.read(cx).value().start().round() as u8;
        let descriptor = match current {
            0..=2 => t("settings.gamescope.sharp_sharpest"),
            3..=7 => t("settings.gamescope.sharp_sharp"),
            8..=13 => t("settings.gamescope.sharp_balanced"),
            14..=18 => t("settings.gamescope.sharp_soft"),
            _ => t("settings.gamescope.sharp_softest"),
        };
        let label = if saved.is_none() && current == 5 {
            t("settings.gamescope.sharp_default")
        } else {
            current.to_string().into()
        };
        let form = cx.entity().downgrade();
        let presets = Button::new("gs-sharp-values")
            .small()
            .ghost()
            .label(label)
            .tooltip(descriptor)
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu, _, _| {
                for (label, val) in [
                    (t("settings.gamescope.sharp_default"), None),
                    (
                        format!("−1 · {}", current.saturating_sub(1)).into(),
                        Some(current.saturating_sub(1)),
                    ),
                    (
                        format!("+1 · {}", (current + 1).min(20)).into(),
                        Some((current + 1).min(20)),
                    ),
                    (t("settings.gamescope.chip_sharpest"), Some(0)),
                    (t("settings.gamescope.chip_sharp"), Some(5)),
                    (t("settings.gamescope.chip_balanced"), Some(10)),
                    (t("settings.gamescope.chip_soft"), Some(15)),
                    (t("settings.gamescope.chip_softest"), Some(20)),
                ] {
                    let form = form.clone();
                    menu = menu.item(PopupMenuItem::new(label).checked(saved == val).on_click(
                        move |_, w, cx| {
                            if let Some(form) = form.upgrade() {
                                form.update(cx, |this, cx| {
                                    this.write(
                                        "gamescope.sharpness",
                                        val.map(|n| n.to_string()).unwrap_or_default().into(),
                                        w,
                                        cx,
                                    )
                                });
                            }
                        },
                    ));
                }
                menu
            });
        row(
            t("settings.gamescope.sharp_short"),
            t("settings.field.gamescope_sharpness.tip"),
            Some(t("settings.gamescope.sharp_hint")),
            h_flex()
                .items_center()
                .gap_1()
                .child(
                    Slider::new(slider)
                        .w(rems(7.))
                        .accessibility_label(t("settings.field.gamescope_sharpness.label")),
                )
                .child(presets)
                .into_any_element(),
            cx,
        )
    }
}
